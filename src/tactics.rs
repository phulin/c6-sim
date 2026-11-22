//! Explicit approximate tactical choices; no native game dependency.
use crate::lifecycle::remove_unit;
use crate::{
    environment::{FormationKind, HistoricMoment, historic_moment},
    fortifications::{self, FortifiedSiteId},
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TacticsState {
    #[serde(default)]
    pub civilian_origins: BTreeMap<UnitId, PlayerId>,
    #[serde(default)]
    pub liberation: BTreeMap<UnitId, PlayerId>,
    #[serde(default)]
    pub free_promotions: BTreeMap<UnitId, u32>,
    #[serde(default)]
    pub promotion_levels: BTreeMap<UnitId, u32>,
    pub units: BTreeMap<UnitId, UnitTactics>,
    pub city_attacks: BTreeSet<CityId>,
    #[serde(default)]
    pub city_attack_counts: BTreeMap<CityId, u32>,
    #[serde(default)]
    pub strongest_ranged: BTreeMap<PlayerId, i32>,
    /// Start Era seed and strongest eligible melee strength recorded on acquisition or upgrade.
    #[serde(default)]
    pub strongest_melee: BTreeMap<PlayerId, i32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnitTactics {
    pub formation: u8,
    pub escort: Option<EscortMembership>,
    /// The compatibility anchor's position in the ordered formation.
    #[serde(default, skip_serializing_if = "escorts::anchor_first")]
    pub escort_anchor_index: usize,
}
impl Default for UnitTactics {
    fn default() -> Self {
        Self {
            formation: 1,
            escort: None,
            escort_anchor_index: 0,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PillageTarget {
    Civilian(UnitId),
    Outpost,
    TribalVillage,
    Improvement,
    Route,
    District,
    Building(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    PlunderTradeRoute {
        unit: UnitId,
        route: TradeRouteId,
    },
    Jump {
        unit: UnitId,
        to: PlotId,
    },
    Paradrop {
        unit: UnitId,
        to: PlotId,
    },
    Pillage {
        unit: UnitId,
        target: PillageTarget,
    },
    Repair {
        unit: UnitId,
        target: PillageTarget,
    },
    DistrictRangedAttack {
        district: DistrictId,
        target: UnitId,
    },
    CityRangedAttack {
        city: CityId,
        target: UnitId,
    },
    CaptureCivilian {
        unit: UnitId,
        target: UnitId,
    },
    FormFormation {
        unit: UnitId,
        other: UnitId,
    },
    /// Select the military anchor and link a unit to it.
    LinkEscort {
        military: UnitId,
        civilian: UnitId,
    },
    /// Select either unit as the initiator, preserving formation insertion order.
    LinkEscortFrom {
        unit: UnitId,
        target: UnitId,
    },
    UnlinkEscort {
        unit: UnitId,
    },
    Promote {
        unit: UnitId,
        promotion: String,
    },
    CoastalRaid {
        unit: UnitId,
        plot: PlotId,
        target: PillageTarget,
    },
    ResolveCivilian {
        unit: UnitId,
        liberate: bool,
    },
    Engineer {
        unit: UnitId,
        work: EngineerWork,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EngineerWork {
    Fort,
    Road,
    MissileSilo,
    Contribute { city: CityId },
    Airstrip,
    Railroad,
    MountainTunnel { plot: PlotId },
}
fn military(rules: &Ruleset, u: &Unit) -> bool {
    military_kind(rules, &u.kind)
}
pub(crate) fn military_kind(rules: &Ruleset, kind: &str) -> bool {
    rules.units.get(kind).is_some_and(|d| {
        d.melee > 0
            && !matches!(
                d.class,
                UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
            )
    })
}
fn civilian(rules: &Ruleset, u: &Unit) -> bool {
    rules
        .units
        .get(u.kind.as_str())
        .is_some_and(|d| d.class == UnitClass::Civilian)
}
mod escorts;
pub(crate) use escorts::{
    EscortGroup, active_group as active_escort, compatible_members as compatible_escort_members,
    group_from as escort_group_from, linked as is_escorted, participants as movement_participants,
    shared_movement as escort_movement_allowance,
};
pub use escorts::{
    EscortMembership, detach_unit, escort, escort_compatible, escort_members, reciprocal_escort,
};

pub fn formation(game: &Game, id: UnitId) -> u8 {
    game.systems
        .tactics
        .units
        .get(&id)
        .map_or(1, |s| s.formation)
}
fn command_player(
    game: &Game,
    actor: PlayerId,
    resolving_liberation: bool,
) -> Result<&Player, String> {
    let p = game.players.get(actor).ok_or("unknown player")?;
    if !p.alive {
        return Err("player eliminated".into());
    }
    if !resolving_liberation && has_pending_decision(game, actor) {
        return Err("resolve civilian liberation first".into());
    }
    Ok(p)
}

pub(crate) fn prepare_trade_plunder(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    route: TradeRouteId,
) -> Result<crate::trade::PlunderPlan, String> {
    command_player(game, actor, false)?;
    crate::trade::prepare_plunder(rules, game, actor, unit, route)
        .map_err(|_| "tactical prerequisites unmet".into())
}

pub(crate) fn apply_trade_plunder(
    rules: &Ruleset,
    game: &mut Game,
    plan: crate::trade::PlunderPlan,
) -> Vec<String> {
    let mut events = plan.apply(rules, game);
    cleanup(game);
    events.push("tactical action completed".into());
    events
}

fn prepare_escort_link(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    command: &Command,
) -> Option<escorts::Link> {
    let (unit, target, legacy) = match *command {
        Command::LinkEscort { military, civilian } => (military, civilian, true),
        Command::LinkEscortFrom { unit, target } => (unit, target, false),
        _ => return None,
    };
    let link = escorts::Link::prepare(rules, &game.systems.tactics.units, unit, target, |id| {
        game.units.get(id).filter(|unit| {
            unit.owner == actor && unit.hp > 0 && !crate::trade::is_active_trader(game, id)
        })
    })?;
    (!legacy || link.matches_legacy(unit, target)).then_some(link)
}

pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    let p = command_player(game, actor, matches!(cmd, Command::ResolveCivilian { .. }))?;
    let own = |id| game.units.get(id).filter(|u| u.owner == actor && u.hp > 0);
    let ready = |id| own(id).filter(|u| !u.movement.is_empty());
    let valid = match cmd {
        Command::PlunderTradeRoute { unit, route } => {
            crate::trade::validate_plunder(rules, game, actor, *unit, *route).is_ok()
        }
        Command::Paradrop { unit, to } => {
            return prepare_paradrop(rules, game, actor, *unit, *to).map(|_| ());
        }
        Command::Jump { unit, to } => ready(*unit).is_some_and(|u| {
            gdr_upgrade(rules, game, *unit, "cybernetics")
                && game.board.distance(u.plot, *to) == Some(2)
                && game
                    .players
                    .get(actor)
                    .is_some_and(|p| p.discovered.contains(to))
                && game.board.neighbors(u.plot).into_iter().any(|mid| {
                    game.board
                        .get(mid)
                        .is_some_and(|p| p.terrain == Terrain::Mountain)
                        && game.board.neighbors(mid).contains(to)
                })
                && crate::query::can_enter(rules, game, *unit, *to)
        }),
        Command::Engineer { unit, work } => {
            engineers::prepare_for_player(rules, game, actor, p, *unit, work).is_some()
        }
        Command::ResolveCivilian { unit, liberate } => {
            CivilianResolutionPlan::prepare_for_player(game, actor, *unit, *liberate).is_some()
        }
        Command::CoastalRaid { unit, plot, target } => {
            coastal::prepare_for_player(rules, game, actor, p, *unit, *plot, target).is_some()
        }
        Command::Pillage { .. } | Command::Repair { .. } => {
            pillage::prepare_for_player(rules, game, actor, cmd).is_some()
        }
        Command::CityRangedAttack { .. } | Command::DistrictRangedAttack { .. } => {
            return DefensiveStrikePlan::prepare(rules, game, actor, cmd).map(|_| ());
        }
        Command::CaptureCivilian { unit, target } => {
            CivilianCapturePlan::prepare_for_player(rules, game, actor, *unit, *target).is_some()
        }
        Command::FormFormation { unit, other } => {
            return FormationPlan::prepare(rules, game, actor, p, *unit, *other).map(|_| ());
        }
        Command::LinkEscort { .. } | Command::LinkEscortFrom { .. } => {
            prepare_escort_link(rules, game, actor, cmd).is_some()
        }
        Command::UnlinkEscort { unit } => own(*unit).is_some() && is_escorted(game, *unit),
        Command::Promote { unit, promotion } => {
            promotions::prepare_for_player(rules, game, actor, p, *unit, promotion).is_some()
        }
    };
    if valid {
        Ok(())
    } else {
        Err("tactical prerequisites unmet".into())
    }
}
pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    if let Command::PlunderTradeRoute { unit, route } = cmd {
        return match prepare_trade_plunder(rules, game, actor, unit, route) {
            Ok(plan) => apply_trade_plunder(rules, game, plan),
            Err(error) => vec![error],
        };
    }
    if let Command::Paradrop { unit, to } = cmd {
        return match prepare_paradrop(rules, game, actor, unit, to) {
            Ok(plan) => apply_paradrop(rules, game, plan),
            Err(error) => vec![error],
        };
    }
    if matches!(
        cmd,
        Command::CityRangedAttack { .. } | Command::DistrictRangedAttack { .. }
    ) {
        return match prepare_defensive_strike(rules, game, actor, &cmd) {
            Ok(plan) => plan.apply(rules, game),
            Err(error) => vec![error],
        };
    }
    if let Command::CoastalRaid {
        unit,
        plot,
        ref target,
    } = cmd
    {
        return match prepare_coastal_raid(rules, game, actor, unit, plot, target) {
            Ok(plan) => plan.apply(rules, game),
            Err(error) => vec![error],
        };
    }
    if let Command::CaptureCivilian { unit, target } = cmd {
        return match prepare_civilian_capture(rules, game, actor, unit, target) {
            Ok(plan) => plan.apply(rules, game),
            Err(error) => vec![error],
        };
    }
    if let Command::ResolveCivilian { unit, liberate } = cmd {
        return match prepare_civilian_resolution(game, actor, unit, liberate) {
            Ok(plan) => plan.apply(rules, game),
            Err(error) => vec![error],
        };
    }
    if let Command::FormFormation { unit, other } = cmd {
        return match prepare_formation(rules, game, actor, unit, other) {
            Ok(plan) => plan.apply(rules, game),
            Err(error) => vec![error],
        };
    }
    if let Command::Engineer { unit, ref work } = cmd {
        return match prepare_engineer_work(rules, game, actor, unit, work) {
            Ok(plan) => plan.apply(rules, game),
            Err(error) => vec![error],
        };
    }
    if let Command::Promote {
        unit,
        ref promotion,
    } = cmd
    {
        return match prepare_promotion(rules, game, actor, unit, promotion) {
            Ok(plan) => plan.apply(rules, game),
            Err(error) => vec![error],
        };
    }
    if matches!(cmd, Command::Pillage { .. } | Command::Repair { .. }) {
        return match prepare_infrastructure_action(rules, game, actor, &cmd) {
            Ok(plan) => plan.apply(rules, game),
            Err(error) => vec![error],
        };
    }
    if let Err(e) = validate(rules, game, actor, &cmd) {
        return vec![e];
    }
    let mut events = vec![];
    match cmd {
        Command::Paradrop { .. } => unreachable!("Paradrop uses a prepared action"),
        Command::PlunderTradeRoute { .. } => unreachable!("trade plunder uses a prepared action"),
        Command::CoastalRaid { .. } => unreachable!("Coastal Raid uses a prepared action"),
        Command::Jump { unit, to } => {
            detach_unit(rules, game, unit);
            update_recovery_after_action(game, unit);
            let u = game.units.get_mut(unit).unwrap();
            u.mark_activity();
            u.plot = to;
            u.movement = crate::MovementPoints::ZERO;
            u.fortified = false;
            u.fortified_turns = 0;
            events.extend(on_unit_enter(rules, game, unit));
        }
        Command::Engineer { .. } => unreachable!("Engineer work uses a prepared action"),
        Command::CaptureCivilian { .. } | Command::ResolveCivilian { .. } => {
            unreachable!("civilian actions carry a prepared plan")
        }
        Command::Pillage { .. } | Command::Repair { .. } => {
            unreachable!("infrastructure actions carry a prepared plan")
        }
        Command::CityRangedAttack { .. } | Command::DistrictRangedAttack { .. } => {
            unreachable!("defensive strikes use a prepared action")
        }
        Command::FormFormation { .. } => unreachable!("formation merges use a prepared action"),
        Command::LinkEscort { .. } | Command::LinkEscortFrom { .. } => {
            prepare_escort_link(rules, game, actor, &cmd)
                .expect("validated escort link")
                .apply(rules, game);
        }
        Command::UnlinkEscort { unit } => {
            let members: Vec<_> = movement_participants(game, unit).collect();
            for member in members {
                game.units.get_mut(member).unwrap().standing_order = StandingOrder::None;
            }
            detach_unit(rules, game, unit);
        }
        Command::Promote { .. } => unreachable!("unit promotions use a prepared action"),
    }
    cleanup(game);
    events.push("tactical action completed".into());
    events
}

pub(crate) struct DefensiveStrikePlan {
    actor: PlayerId,
    site: FortifiedSiteId,
    city: CityId,
    origin: PlotId,
    target: UnitId,
    owner: PlayerId,
    plot: PlotId,
    hp: i32,
}

pub(crate) fn prepare_defensive_strike(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<DefensiveStrikePlan, String> {
    command_player(game, actor, false)?;
    DefensiveStrikePlan::prepare(rules, game, actor, cmd)
}

impl DefensiveStrikePlan {
    fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        cmd: &Command,
    ) -> Result<Self, String> {
        let (site_id, target) = match *cmd {
            Command::CityRangedAttack { city, target } => (FortifiedSiteId::City(city), target),
            Command::DistrictRangedAttack { district, target } => {
                (FortifiedSiteId::District(district), target)
            }
            _ => unreachable!("preparation requires a defensive strike command"),
        };
        let (site, defender) = fortifications::ready_shot(rules, game, actor, site_id, target)
            .ok_or("tactical prerequisites unmet")?;
        Ok(Self {
            actor,
            site: site.id,
            city: site.city,
            origin: site.plot,
            target,
            owner: defender.owner,
            plot: defender.plot,
            hp: defender.hp,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            site,
            city,
            origin,
            target,
            owner,
            plot,
            hp,
        } = self;
        let strength = match site {
            FortifiedSiteId::City(city) => city_ranged_strength(rules, game, city),
            FortifiedSiteId::District(_) => {
                cities::uninjured_city_ranged_strength(rules, game, city, actor)
            }
        } + crate::congress::emergency_city_strike_bonus(game, actor, owner);
        let defense = crate::query::unit_defensive_strength(rules, game, target).unwrap()
            + crate::civilization::enkidu::strength(rules, game, owner, actor)
            + combat_modifier(
                rules,
                game,
                target,
                &CombatContext {
                    opponent: Some(site.into()),
                    attacking: false,
                    method: AttackMethod::CityRanged,
                    from: origin,
                    to: plot,
                },
            )
            + crate::engine::terrain_and_fortification_defense(rules, game, target)
            + crate::diplomacy::defensive_unit_bonus(game, owner, plot);
        let mut events = Vec::new();
        let roll = roll_damage_base(&mut game.rng.gameplay);
        let damage = CombatDamageRoll::from_strengths(strength, defense, roll).against_unit();
        let lost = hp <= damage;
        let location = match site {
            FortifiedSiteId::City(_) => crate::diplomacy::BattleLocation::CityCenter {
                target_plot: plot,
                city_owner: actor,
            },
            FortifiedSiteId::District(_) => crate::diplomacy::BattleLocation::Plot(plot),
        };
        crate::diplomacy::record_battle(rules, game, actor, owner, location, false, lost);
        let shared = crate::civilization::enkidu::recipient(rules, game, target, actor);
        crate::air::mark_patrol_combat(game, target);
        game.units.get_mut(target).unwrap().hp -= damage;
        if lost {
            crate::engine::defeat::resolve(
                rules,
                game,
                target,
                &crate::engine::defeat::Killer::city(actor),
                &mut events,
            );
        } else {
            let xp = experience_gain(rules, game, target, Experience::CityDefense);
            let shared_gain = shared.map_or(0, |r| {
                shared_experience_gain(rules, game, r.unit, Experience::CityDefense)
            });
            award_experience(game, target, xp);
            crate::civilization::enkidu::share_xp(game, shared, shared_gain);
        }
        match site {
            FortifiedSiteId::City(city) => {
                game.systems.tactics.city_attacks.insert(city);
                *game
                    .systems
                    .tactics
                    .city_attack_counts
                    .entry(city)
                    .or_default() += 1;
            }
            FortifiedSiteId::District(district) => {
                game.districts
                    .get_mut(district)
                    .unwrap()
                    .fortification
                    .as_mut()
                    .unwrap()
                    .shots_used += 1;
            }
        }
        cleanup(game);
        events.push("tactical action completed".into());
        events
    }
}

/// Shared infrastructure damage and immediate consequences, without loot or movement costs.
/// Callers must validate the target first.
pub(crate) fn damage_infrastructure(
    rules: &Ruleset,
    game: &mut Game,
    plot: PlotId,
    target: &PillageTarget,
) {
    let tile = game.board.get(plot).unwrap();
    let damage = InfrastructureDamage::on_tile(plot, tile, target.clone());
    set_infrastructure_damage(rules, game, &damage, false);
}
struct InfrastructureDamage {
    plot: PlotId,
    district: Option<DistrictId>,
    target: PillageTarget,
}

impl InfrastructureDamage {
    fn on_tile(plot: PlotId, tile: &Plot, target: PillageTarget) -> Self {
        Self {
            plot,
            district: tile.district,
            target,
        }
    }

    fn district_target(&self) -> bool {
        matches!(
            self.target,
            PillageTarget::District | PillageTarget::Building(_)
        )
    }
}

fn set_infrastructure_damage(
    rules: &Ruleset,
    game: &mut Game,
    damage: &InfrastructureDamage,
    repair: bool,
) {
    let InfrastructureDamage {
        plot,
        district,
        ref target,
        ..
    } = *damage;
    if !repair && damage.district_target() {
        crate::religion::on_military_district_pillaged(game, district.unwrap());
    }
    match target {
        PillageTarget::Outpost | PillageTarget::TribalVillage | PillageTarget::Civilian(_) => {
            unreachable!("non-infrastructure coastal target")
        }
        PillageTarget::Improvement => {
            game.board
                .get_mut(plot)
                .unwrap()
                .improvement
                .as_mut()
                .unwrap()
                .pillaged = !repair
        }
        PillageTarget::Route => game.board.get_mut(plot).unwrap().route_pillaged = !repair,
        PillageTarget::District => {
            game.districts.get_mut(district.unwrap()).unwrap().pillaged = !repair
        }
        PillageTarget::Building(k) => game
            .districts
            .get_mut(district.unwrap())
            .unwrap()
            .buildings
            .set_pillaged(k, !repair),
    }
    if damage.district_target() {
        let city = game.districts.get(district.unwrap()).unwrap().city;
        crate::environment::refresh_city_free_power(rules, game, city);
    } else if matches!(target, PillageTarget::Improvement)
        && crate::environment::plot_has_renewable_improvement(game, plot)
    {
        crate::environment::refresh_plot_free_power(rules, game, plot);
    }
    if !repair {
        if let Some(id) = district {
            crate::air::scatter_pillaged_base(rules, game, crate::air::Base::Aerodrome(id));
        }
        crate::air::scatter_pillaged_base(rules, game, crate::air::Base::Airstrip(plot));
    }
}

fn pillage_movement_cost(game: &Game, unit: UnitId) -> crate::MovementPoints {
    crate::MovementPoints::from_whole(
        crate::civilization::complete::pillage_movement_cost(game, unit)
            .unwrap_or(if has(game, unit, "depredation") { 1 } else { 3 }),
    )
}

struct InfrastructurePillage {
    damage: InfrastructureDamage,
    family: Key,
    reward: pillage::Reward,
}

struct PillageEffects {
    movement_cost: crate::MovementPoints,
    shared: Option<crate::civilization::enkidu::Recipient>,
}

fn apply_pillage(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    unit: UnitId,
    pillage: InfrastructurePillage,
    shared: Option<crate::civilization::enkidu::Recipient>,
) {
    set_infrastructure_damage(rules, game, &pillage.damage, false);
    let effects = PillageEffects {
        movement_cost: pillage_movement_cost(game, unit),
        shared,
    };
    finish_pillage(rules, game, actor, unit, pillage, effects);
}

fn finish_pillage(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    unit: UnitId,
    pillage: InfrastructurePillage,
    effects: PillageEffects,
) {
    let u = game.units.get_mut(unit).unwrap();
    u.preserve_legacy_recovery_eligibility();
    u.mark_activity();
    u.movement = u.movement.spend(effects.movement_cost);
    let bonus = crate::civilization::complete::pillage_bonus(rules, game, unit, &pillage.family);
    let (mut reward, healing) =
        pillage
            .reward
            .scale(rules, game, actor, pillage.damage.district_target());
    reward += bonus;
    crate::civilization::enkidu::share_plunder(rules, game, effects.shared, reward, healing);
    let p = game.players.get_mut(actor).unwrap();
    p.add_generated_gold_saturating(reward.gold);
    p.add_generated_faith_saturating(reward.faith);
    crate::research::credit_yields(rules, game, actor, reward.science, reward.culture);
    let u = game.units.get_mut(unit).unwrap();
    u.hp = (u.hp + healing).min(100);
}
fn transfer_civilian(rules: &Ruleset, game: &mut Game, actor: PlayerId, id: UnitId) {
    let old = game.units.get(id).unwrap().owner;
    let original = *game
        .systems
        .tactics
        .civilian_origins
        .entry(id)
        .or_insert(old);
    crate::engine::transfer_unit(rules, game, id, actor).expect("validated civilian recipient");
    if original != old && original != actor && !crate::systems::is_at_war(game, actor, original) {
        game.systems.tactics.liberation.insert(id, original);
    }
}

/// No recipient means the captor's civilian slot is occupied.
fn resolve_hostile_civilian_loss(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    capture: Option<(PlayerId, UnitId)>,
    events: &mut Vec<String>,
) {
    let unit = game.units.get(id).unwrap();
    let owner = unit.owner;
    let founding_unit = unit.hp > 0 && rules.units[unit.kind.as_str()].can_found;
    if let Some((recipient, captor)) = capture {
        transfer_civilian(rules, game, recipient, id);
        crate::npc::record_captive(game, captor, id);
    } else {
        remove_unit(rules, game, id);
    }

    if founding_unit
        && game.players.get(owner).is_some_and(|player| {
            player.alive
                && player.kind == PlayerKind::Major
                && player.cities.is_empty()
                && player.capital_identity.is_none()
                && !player.units.iter().any(|&id| {
                    game.units.get(id).is_some_and(|unit| {
                        unit.owner == owner
                            && unit.hp > 0
                            && rules.units[unit.kind.as_str()].can_found
                    })
                })
        })
    {
        crate::lifecycle::eliminate_player(rules, game, owner);
        events.push(format!(
            "Player {} defeated after losing their last Settler",
            owner.0
        ));
    }
}

pub fn on_unit_enter(rules: &Ruleset, game: &mut Game, id: UnitId) -> Vec<String> {
    on_unit_enter_with_capture(rules, game, id, true)
}

pub(crate) fn on_unit_enter_without_capture(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
) -> Vec<String> {
    on_unit_enter_with_capture(rules, game, id, false)
}

fn on_unit_enter_with_capture(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    capture: bool,
) -> Vec<String> {
    let Some(u) = game.units.get(id) else {
        return vec![];
    };
    let (actor, plot, is_military, land, embarked) = (
        u.owner,
        u.plot,
        military(rules, u),
        rules
            .units
            .get(u.kind.as_str())
            .is_some_and(|d| d.domain == Domain::Land),
        u.embarked,
    );
    let mut events = vec![];
    crate::npc::on_unit_enter(rules, game, id);
    if land && !embarked {
        if clear_outpost(rules, game, id, plot) {
            events.push("barbarian camp cleared".into());
        }
        if let Some(reward) = crate::npc::collect_village(rules, game, id, plot) {
            events.push(format!("Tribal village reward: {reward:?}"));
        }
        events.extend(crate::environment::collect_meteor_site(
            rules, game, actor, plot,
        ));
    }
    if !capture || !is_military || embarked {
        return events;
    }
    events.extend(crate::culture::on_hostile_person_entry_on_surface(
        rules,
        game,
        actor,
        plot,
        crate::bridges::deck(rules, game, plot).then_some(land && !embarked),
    ));
    let destroyed: Vec<_> = game
        .units
        .iter()
        .filter(|(_, v)| {
            v.plot == plot
                && (!crate::bridges::deck(rules, game, plot)
                    || (land && !embarked) == crate::bridges::deck_unit(rules, &v.kind, v.embarked))
                && crate::systems::is_at_war(game, actor, v.owner)
                && (rules
                    .units
                    .get(v.kind.as_str())
                    .is_some_and(|d| d.class == UnitClass::Support)
                    || matches!(
                        v.kind.as_str(),
                        "naturalist" | "archaeologist" | "rock_band"
                    ))
        })
        .map(|(id, _)| id)
        .collect();
    for target in destroyed {
        if rules.units[game.units.get(target).unwrap().kind.as_str()].class == UnitClass::Support {
            let killer = crate::engine::defeat::Killer::unit(game, id);
            let victim = game.units.get(target).unwrap().clone();
            game.units.get_mut(target).unwrap().hp = 0;
            crate::diplomacy::record_battle(
                rules,
                game,
                actor,
                victim.owner,
                crate::diplomacy::BattleLocation::Plot(victim.plot),
                false,
                true,
            );
            crate::engine::defeat::resolve(rules, game, target, &killer, &mut events);
        } else {
            remove_unit(rules, game, target);
        }
        events.push("hostile noncapturable unit destroyed".into());
    }
    let targets: Vec<_> = game
        .units
        .iter()
        .filter(|(target, v)| {
            v.plot == plot
                && (!crate::bridges::deck(rules, game, plot)
                    || (land && !embarked) == crate::bridges::deck_unit(rules, &v.kind, v.embarked))
                && capturable_civilian(rules, game, *target)
                && crate::systems::is_at_war(game, actor, v.owner)
        })
        .map(|(id, _)| id)
        .collect();
    for target in targets {
        // Defeating an unfounded player can remove later targets in this stack.
        if !game.units.contains(target) {
            continue;
        }
        if game.units.iter().any(|(_, u)| {
            u.owner == actor
                && u.plot == plot
                && civilian(rules, u)
                && (!crate::bridges::deck(rules, game, plot)
                    || (land && !embarked) == crate::bridges::deck_unit(rules, &u.kind, u.embarked))
        }) {
            resolve_hostile_civilian_loss(rules, game, target, None, &mut events);
            events.push("hostile civilian removed: civilian slot occupied".into());
        } else {
            resolve_hostile_civilian_loss(rules, game, target, Some((actor, id)), &mut events);
            events.push("civilian captured".into());
        }
    }
    events
}
pub fn cleanup(game: &mut Game) {
    game.systems
        .tactics
        .promotion_levels
        .retain(|id, _| game.units.contains(*id));
    game.systems
        .tactics
        .free_promotions
        .retain(|id, n| game.units.contains(*id) && *n > 0);
    game.systems
        .tactics
        .civilian_origins
        .retain(|id, _| game.units.contains(*id));
    game.systems
        .tactics
        .liberation
        .retain(|id, _| game.units.contains(*id));
    game.systems
        .tactics
        .units
        .retain(|id, _| game.units.contains(*id));
    escorts::clear_invalid(game);
    game.systems
        .tactics
        .city_attack_counts
        .retain(|id, _| game.cities.contains(*id));
    game.systems
        .tactics
        .city_attacks
        .retain(|id| game.cities.contains(*id));
}
pub fn on_player_turn(_rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    for (_, d) in game.districts.iter_mut() {
        if game.cities.get(d.city).is_some_and(|c| c.owner == actor)
            && let Some(f) = &mut d.fortification
        {
            f.shots_used = 0;
        }
    }
    game.systems
        .tactics
        .city_attack_counts
        .retain(|id, _| game.cities.get(*id).is_some_and(|c| c.owner != actor));
    game.systems
        .tactics
        .city_attacks
        .retain(|id| game.cities.get(*id).is_some_and(|c| c.owner != actor));
    cleanup(game);
}
pub(crate) mod combat_assessment;
mod paradrop;
pub(crate) use paradrop::{
    Plan as ParadropPlan, apply_prepared as apply_paradrop, prepare as prepare_paradrop,
};
mod observation;
pub use observation::{action_options, concealed, reveals_concealed};
mod cities;
pub use cities::{city_defense_strength, city_ranged_strength, formation_base_strength};
pub(crate) use cities::{garrisoned_district_base_strength, historical_district_base_strength};
mod experience;
pub use experience::{
    Experience, experience_gain, inherited_experience_percent, shared_experience_gain,
    training_experience_percent, training_movement_bonus,
};
pub(crate) use experience::{
    ReconDiscovery, award_experience, award_recon_discovery_experience, record_training_experience,
    training_movement_instruction,
};
pub(crate) mod pillage;
pub(crate) use pillage::{Plan as InfrastructurePlan, prepare as prepare_infrastructure_action};
pub use pillage::{Plunder, pillage_reward, plunder, scaled_pillage_amount};
mod repair;
pub use repair::{RepairTarget, complete_repair, repair_candidates, repair_cost, validate_repair};
mod coastal;
pub(crate) use coastal::{Plan as CoastalRaidPlan, prepare as prepare_coastal_raid};
mod civilian_actions;
pub(crate) use civilian_actions::{
    CapturePlan as CivilianCapturePlan, ResolutionPlan as CivilianResolutionPlan,
    prepare_capture as prepare_civilian_capture, prepare_resolution as prepare_civilian_resolution,
};
mod engineers;
pub(crate) use engineers::{Plan as EngineerPlan, prepare as prepare_engineer_work};
mod promotions;
pub use promotions::{PROMOTIONS, PromotionDef, PromotionId, PromotionSet, promotion_choices};
pub(crate) use promotions::{Plan as PromotionPlan, prepare as prepare_promotion};
mod combat;
pub use combat::*;
/// Use the normal reciprocal formation for a Barbarian escort operation.
pub(crate) fn form_captive_escort(
    rules: &Ruleset,
    game: &mut Game,
    captor: UnitId,
    captive: UnitId,
) -> bool {
    if is_escorted(game, captor) {
        return false;
    }
    let Some(link) =
        escorts::Link::prepare(rules, &game.systems.tactics.units, captor, captive, |id| {
            game.units.get(id).filter(|unit| unit.hp > 0)
        })
        .filter(|link| link.matches_legacy(captor, captive))
    else {
        return false;
    };
    link.apply(rules, game);
    true
}

/// Place a single participant after the caller has validated the full movement.
pub fn move_escort(
    rules: &Ruleset,
    game: &mut Game,
    other: UnitId,
    to: PlotId,
    remaining: crate::MovementPoints,
) {
    let embarked = game
        .units
        .get(other)
        .is_some_and(|u| crate::bridges::embarked_after(rules, game, u, to));
    place_moving_unit(game, other, to, remaining, embarked);
}

pub(crate) fn place_moving_unit(
    game: &mut Game,
    unit: UnitId,
    to: PlotId,
    remaining: crate::MovementPoints,
    embarked: bool,
) {
    if let Some(v) = game.units.get_mut(unit) {
        v.mark_activity();
        v.plot = to;
        v.embarked = embarked;
        v.movement = remaining;
    }
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out = vec![];
    for &unit in &p.units {
        let Some(u) = game.units.get(unit) else {
            continue;
        };
        let mut targets = vec![
            PillageTarget::Improvement,
            PillageTarget::Route,
            PillageTarget::District,
        ];
        if let Some(district) = game
            .board
            .get(u.plot)
            .and_then(|p| p.district)
            .and_then(|id| game.districts.get(id))
        {
            targets.extend(
                district
                    .buildings
                    .unpillaged()
                    .chain(district.buildings.pillaged())
                    .cloned()
                    .map(PillageTarget::Building),
            );
        }
        for target in targets {
            out.push(Command::Pillage {
                unit,
                target: target.clone(),
            });
            out.push(Command::Repair { unit, target });
        }
        out.push(Command::UnlinkEscort { unit });
        out.push(Command::ResolveCivilian {
            unit,
            liberate: false,
        });
        out.push(Command::ResolveCivilian {
            unit,
            liberate: true,
        });
        for work in [
            EngineerWork::Fort,
            EngineerWork::Airstrip,
            EngineerWork::Railroad,
        ] {
            out.push(Command::Engineer { unit, work });
        }
        if gdr_upgrade(rules, game, unit, "cybernetics") {
            for to in game.board.ids() {
                out.push(Command::Jump { unit, to });
            }
        }
        for &city in &p.cities {
            out.push(Command::Engineer {
                unit,
                work: EngineerWork::Contribute { city },
            });
        }
        for plot in game.board.neighbors(u.plot) {
            out.push(Command::Engineer {
                unit,
                work: EngineerWork::MountainTunnel { plot },
            });
            for target in [
                PillageTarget::Improvement,
                PillageTarget::District,
                PillageTarget::Outpost,
            ] {
                out.push(Command::CoastalRaid { unit, plot, target });
            }
            for (civilian, v) in game
                .units
                .iter()
                .filter(|(_, v)| v.plot == plot && civilian(rules, v))
            {
                let _ = v;
                out.push(Command::CoastalRaid {
                    unit,
                    plot,
                    target: PillageTarget::Civilian(civilian),
                });
            }
            if let Some(d) = game
                .board
                .get(plot)
                .and_then(|p| p.district)
                .and_then(|id| game.districts.get(id))
            {
                for building in d.operating_buildings() {
                    out.push(Command::CoastalRaid {
                        unit,
                        plot,
                        target: PillageTarget::Building(building.clone()),
                    });
                }
            }
        }
        for promotion in promotion_choices(rules, u) {
            out.push(Command::Promote {
                unit,
                promotion: promotion.into(),
            });
        }
        for &other in &p.units {
            out.push(Command::FormFormation { unit, other });
            let link = Command::LinkEscortFrom {
                unit,
                target: other,
            };
            if let Some(plan) = prepare_escort_link(rules, game, actor, &link) {
                out.push(if plan.matches_legacy(unit, other) {
                    Command::LinkEscort {
                        military: unit,
                        civilian: other,
                    }
                } else {
                    link
                });
            }
        }
        for (route, r) in game.trade_routes.iter() {
            if game
                .units
                .get(r.trader)
                .is_some_and(|u| p.visible.contains(&u.plot))
            {
                out.push(Command::PlunderTradeRoute { unit, route });
            }
        }
        for (target, v) in game.units.iter() {
            if p.visible.contains(&v.plot) {
                out.push(Command::CaptureCivilian { unit, target });
            }
        }
    }
    for &city in &p.cities {
        for (target, v) in game.units.iter() {
            if p.visible.contains(&v.plot) {
                out.push(Command::CityRangedAttack { city, target });
            }
        }
    }
    for (district, d) in game.districts.iter() {
        if d.fortification.is_some() && game.cities.get(d.city).is_some_and(|c| c.owner == actor) {
            for (target, _) in game.units.iter() {
                out.push(Command::DistrictRangedAttack { district, target });
            }
        }
    }
    out.retain(|c| validate(rules, game, actor, c).is_ok());
    out.extend(paradrop::legal_commands(rules, game, actor));
    out
}

/// Structural checks for imported typed tactical state; never draws randomness.
pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    if game
        .systems
        .tactics
        .promotion_levels
        .iter()
        .any(|(id, level)| {
            game.units.get(*id).is_none_or(|u| {
                // A formation can inherit a level even if an ordered promotion grant fails.
                let max_level = if formation(game, *id) > 1 {
                    promotions::formation_level_limit(rules, u)
                } else {
                    u.promotions.len()
                };
                *level as usize > max_level
            })
        })
    {
        return Err("invalid consumed promotion level".into());
    }
    if game
        .systems
        .tactics
        .free_promotions
        .iter()
        .any(|(id, n)| *n == 0 || !game.units.get(*id).is_some_and(|u| military(rules, u)))
    {
        return Err("invalid free promotion credit".into());
    }
    if game
        .systems
        .tactics
        .strongest_ranged
        .iter()
        .any(|(id, n)| !game.players.contains(*id) || *n < 0)
    {
        return Err("invalid historical ranged strength".into());
    }
    if game
        .systems
        .tactics
        .city_attack_counts
        .iter()
        .any(|(id, n)| *n == 0 || !game.systems.tactics.city_attacks.contains(id))
    {
        return Err("inconsistent city attack count".into());
    }

    for (&id, &owner) in &game.systems.tactics.civilian_origins {
        if !game.units.get(id).is_some_and(|u| civilian(rules, u)) || !game.players.contains(owner)
        {
            return Err("invalid civilian origin".into());
        }
    }
    for (&id, &owner) in &game.systems.tactics.liberation {
        if game.systems.tactics.civilian_origins.get(&id) != Some(&owner)
            || !game.units.get(id).is_some_and(|u| u.owner != owner)
        {
            return Err("invalid civilian liberation decision".into());
        }
    }
    for (&id, state) in &game.systems.tactics.units {
        let unit = game
            .units
            .get(id)
            .ok_or("tactics references missing unit")?;
        if !(1..=3).contains(&state.formation)
            || state.formation > 1
                && (!military(rules, unit)
                    || rules.units[unit.kind.as_str()].domain == Domain::Air
                    || rules.units[unit.kind.as_str()].class == UnitClass::GiantDeathRobot)
        {
            return Err("invalid military formation".into());
        }
        if state.escort.is_none() && state.escort_anchor_index != 0 {
            return Err("invalid escort anchor position".into());
        }
        if state.escort.is_some() {
            let group = escort_group_from(&game.systems.tactics.units, id)?
                .ok_or("missing escort formation")?;
            if !escorts::valid_members(rules, game, group)
                || crate::trade::is_active_trader(game, id)
                || group
                    .members()
                    .filter(|&member| {
                        game.units
                            .get(member)
                            .unwrap()
                            .standing_order
                            .automates_movement()
                    })
                    .count()
                    > 1
            {
                return Err("invalid escort formation".into());
            }
        }
    }
    if game
        .systems
        .tactics
        .city_attack_counts
        .keys()
        .any(|id| !game.cities.contains(*id))
    {
        return Err("cityattackcounts references missingcity".into());
    }
    if game
        .systems
        .tactics
        .city_attacks
        .iter()
        .any(|id| !game.cities.contains(*id))
    {
        return Err("city attack references missing city".into());
    }
    Ok(())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Observation {
    pub outer_recovery: BTreeMap<CityId, crate::fortifications::RecoveryView>,
    pub fortified_sites: BTreeMap<DistrictId, crate::fortifications::FortifiedSiteView>,
    pub units: BTreeMap<UnitId, UnitTactics>,
    #[serde(default)]
    pub promotion_levels: BTreeMap<UnitId, u32>,
    pub free_promotions: BTreeMap<UnitId, u32>,
    pub promotion_choices: BTreeMap<UnitId, Vec<String>>,
    pub liberation: BTreeMap<UnitId, PlayerId>,
    pub city_attacks: BTreeSet<CityId>,
    #[serde(default)]
    pub city_attacks_remaining: BTreeMap<CityId, u32>,
    #[serde(default)]
    pub formation_limits: BTreeMap<UnitId, u8>,
    #[serde(default)]
    pub coastal_raiders: BTreeSet<UnitId>,
    #[serde(default)]
    pub visible_districts: BTreeMap<DistrictId, VisibleDistrict>,
    /// Intact buildings on visible hostile districts reachable by a ready ground/coastal pillager or bomber.
    /// An empty set means the district has no intact buildings. Missing plots are undisclosed.
    #[serde(default)]
    pub local_pillage_buildings: BTreeMap<PlotId, BTreeSet<Key>>,
    #[serde(default)]
    pub visible_outposts: BTreeSet<PlotId>,
    #[serde(default)]
    pub living_liberation_owners: BTreeSet<PlayerId>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VisibleDistrict {
    pub layout: crate::model::DistrictLayout,
    #[serde(default)]
    pub construction: crate::production::ConstructionStatus,
    pub city: CityId,
    pub plot: PlotId,
    pub kind: String,
    pub pillaged: bool,
}
pub(crate) fn observe_movement(rules: &Ruleset, game: &Game, actor: PlayerId) -> Observation {
    let Some(player) = game.players.get(actor) else {
        return Observation::default();
    };
    Observation {
        fortified_sites: game
            .districts
            .iter()
            .filter(|(_, d)| {
                player.visible.contains(&d.plot)
                    || game.cities.get(d.city).is_some_and(|c| c.owner == actor)
            })
            .filter_map(|(id, _)| {
                crate::fortifications::observe_site(
                    rules,
                    game,
                    crate::fortifications::FortifiedSiteId::District(id),
                    actor,
                )
                .map(|s| (id, s))
            })
            .collect(),
        visible_districts: game
            .districts
            .iter()
            .filter(|(_, d)| player.visible.contains(&d.plot))
            .map(|(id, d)| {
                (
                    id,
                    VisibleDistrict {
                        layout: d.layout.clone(),
                        construction: d.construction,
                        city: d.city,
                        plot: d.plot,
                        kind: d.kind.to_string(),
                        pillaged: d.pillaged,
                    },
                )
            })
            .collect(),
        units: game
            .systems
            .tactics
            .units
            .iter()
            .filter(|(id, _)| game.units.get(**id).is_some_and(|u| u.owner == actor))
            .map(|(id, s)| (*id, s.clone()))
            .collect(),
        liberation: game
            .systems
            .tactics
            .liberation
            .iter()
            .filter(|(id, _)| game.units.get(**id).is_some_and(|u| u.owner == actor))
            .map(|(id, p)| (*id, *p))
            .collect(),
        ..Default::default()
    }
}

pub fn observe(rules: &Ruleset, game: &Game, actor: PlayerId) -> Observation {
    let Some(player) = game.players.get(actor) else {
        return Observation::default();
    };
    Observation {
        outer_recovery: player
            .cities
            .iter()
            .copied()
            .map(|city| {
                (
                    city,
                    crate::fortifications::recovery_view(rules, game, city),
                )
            })
            .collect(),
        promotion_levels: game
            .units
            .iter()
            .filter(|(_, u)| u.owner == actor)
            .map(|(id, _)| (id, promotion_level(game, id)))
            .collect(),
        city_attacks_remaining: game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == actor)
            .map(|(id, _)| {
                (
                    id,
                    (1 + crate::diplomacy::extra_city_ranged_attacks(game, id)).saturating_sub(
                        game.systems
                            .tactics
                            .city_attack_counts
                            .get(&id)
                            .copied()
                            .unwrap_or(u32::from(game.systems.tactics.city_attacks.contains(&id))),
                    ),
                )
            })
            .collect(),
        formation_limits: game
            .units
            .iter()
            .filter(|(_, u)| u.owner == actor)
            .map(|(id, u)| {
                let naval = rules
                    .units
                    .get(u.kind.as_str())
                    .is_some_and(|d| d.domain == Domain::Sea);
                let limit =
                    if player.kind == PlayerKind::CityState
                        || crate::diplomacy::is_levied_unit(game, id)
                    {
                        1
                    } else if player.civics.contains(
                        crate::civilization::complete::formation_civic(rules, player, naval, 3),
                    ) {
                        3
                    } else if player.civics.contains(
                        crate::civilization::complete::formation_civic(rules, player, naval, 2),
                    ) {
                        2
                    } else {
                        1
                    };
                (id, limit)
            })
            .collect(),
        coastal_raiders: game
            .units
            .iter()
            .filter(|(_, u)| u.owner == actor)
            .filter(|(id, _)| crate::civilization::complete::can_coastal_raid(rules, game, *id))
            .map(|(id, _)| id)
            .collect(),
        local_pillage_buildings: pillage::observe_buildings(rules, game, actor, player),
        visible_outposts: game
            .world
            .camps
            .keys()
            .filter(|plot| player.visible.contains(plot))
            .copied()
            .collect(),
        living_liberation_owners: game
            .systems
            .tactics
            .liberation
            .values()
            .filter(|id| game.players.get(**id).is_some_and(|p| p.alive))
            .copied()
            .collect(),
        free_promotions: game
            .systems
            .tactics
            .free_promotions
            .iter()
            .filter(|(id, _)| game.units.get(**id).is_some_and(|u| u.owner == actor))
            .map(|(id, n)| (*id, *n))
            .collect(),
        promotion_choices: game
            .units
            .iter()
            .filter(|(_, u)| u.owner == actor)
            .map(|(id, u)| {
                (
                    id,
                    promotion_choices(rules, u)
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                )
            })
            .collect(),
        city_attacks: game
            .systems
            .tactics
            .city_attacks
            .iter()
            .filter(|id| game.cities.get(**id).is_some_and(|c| c.owner == actor))
            .copied()
            .collect(),
        ..observe_movement(rules, game, actor)
    }
}
pub fn unit_pending(game: &Game, id: UnitId) -> bool {
    game.systems.tactics.liberation.contains_key(&id)
}
pub fn has_pending_decision(game: &Game, actor: PlayerId) -> bool {
    game.systems
        .tactics
        .liberation
        .keys()
        .any(|id| game.units.get(*id).is_some_and(|u| u.owner == actor))
}

/// Standard speed cumulative XP thresholds for successive choices (15, 45, 90, 150, ...).
pub fn experience_required(already_selected: usize) -> u32 {
    let n = (already_selected as u32).saturating_add(1);
    15u32.saturating_mul(n).saturating_mul(n.saturating_add(1)) / 2
}

// Scale each cumulative threshold and round down. The simulator applies this
// rounding consistently at higher levels as well as the reported early levels.
fn experience_required_at_speed(already_selected: usize, speed_percent: u32) -> u32 {
    let standard = u64::from(experience_required(already_selected));
    let scaled = standard * u64::from(speed_percent) / 100;
    u32::try_from(scaled.max(1)).unwrap_or(u32::MAX)
}

/// Keep the strongest eligible unit stats from production, purchase and upgrades.
pub fn on_unit_created(rules: &Ruleset, game: &mut Game, id: UnitId) {
    cities::record_unit_strength(rules, game, id);
}

pub fn can_pillage_building(rules: &Ruleset, district: &District, building: &str) -> bool {
    pillage::building_is_exposed(
        rules,
        &district.kind,
        district.buildings.unpillaged().map(String::as_str),
        building,
    )
}

pub(crate) struct FormationPlan {
    actor: PlayerId,
    survivor: UnitId,
    consumed: UnitId,
    rank: Formation,
    domain: Domain,
}

pub(crate) fn prepare_formation(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    survivor: UnitId,
    consumed: UnitId,
) -> Result<FormationPlan, String> {
    let player = command_player(game, actor, false)?;
    FormationPlan::prepare(rules, game, actor, player, survivor, consumed)
}

impl FormationPlan {
    fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        player: &Player,
        survivor: UnitId,
        consumed: UnitId,
    ) -> Result<Self, String> {
        let error = "tactical prerequisites unmet";
        let own = |id| game.units.get(id).filter(|u| u.owner == actor && u.hp > 0);
        let first = own(survivor).ok_or(error)?;
        let second = own(consumed).ok_or(error)?;
        let definition = rules.units.get(first.kind.as_str()).ok_or(error)?;
        let domain = definition.domain;
        if survivor == consumed
            || first.movement.is_empty()
            || first.kind != second.kind
            || !military(rules, first)
            || domain == Domain::Air
            || definition.class == UnitClass::GiantDeathRobot
            || player.kind == PlayerKind::CityState
            || crate::diplomacy::is_levied_unit(game, survivor)
            || crate::diplomacy::is_levied_unit(game, consumed)
            || game
                .board
                .distance(first.plot, second.plot)
                .is_none_or(|d| d > 1)
        {
            return Err(error.into());
        }
        let rank = match (formation(game, survivor), formation(game, consumed)) {
            (1, 1) => Formation::CorpsOrFleet,
            (1, 2) | (2, 1) => Formation::ArmyOrArmada,
            _ => return Err(error.into()),
        };
        let civic = crate::civilization::complete::formation_civic(
            rules,
            player,
            domain == Domain::Sea,
            rank.size(),
        );
        if !player.civics.contains(civic) {
            return Err(error.into());
        }
        Ok(Self {
            actor,
            survivor,
            consumed,
            rank,
            domain,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            survivor,
            consumed,
            rank,
            domain,
        } = self;
        let level = promotion_level(game, survivor).max(promotion_level(game, consumed));
        let threshold =
            experience_required_at_speed(level as usize, crate::environment::speed_percent(game));
        let source = game.units.get(consumed).unwrap();
        let promotions = source.promotions.clone();
        let abilities = source.permanent_abilities.clone();
        let (hp, experience, charges) = (source.hp, source.experience, source.charges);
        let dest = game.units.get_mut(survivor).unwrap();
        promotions::inherit_formation_promotions(rules, dest, &promotions);
        for (ability, amount) in abilities {
            dest.permanent_abilities.entry(ability).or_insert(amount);
        }
        dest.experience = dest.experience.max(experience).min(threshold);
        dest.hp = (dest.hp + hp + 1) / 2;
        dest.charges = dest.charges.max(charges);
        dest.movement = crate::MovementPoints::ZERO;
        game.systems
            .tactics
            .promotion_levels
            .insert(survivor, level);
        crate::civilization::complete::merge_unit_effects(game, survivor, consumed, false);
        crate::geography::merge_unit_effects(game, survivor, consumed);
        remove_unit(rules, game, consumed);
        grant_formation(rules, game, survivor, rank).expect("validated unit formation");
        if let Some(formation) = FormationKind::from_rank(domain, rank.unit_formation()) {
            historic_moment(game, actor, HistoricMoment::FirstFormation { formation });
        }
        cleanup(game);
        vec!["tactical action completed".into()]
    }
}

/// A persistent military formation, independent of its land/sea display name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Formation {
    CorpsOrFleet,
    ArmyOrArmada,
}
impl Formation {
    pub fn size(self) -> u8 {
        self.unit_formation().size()
    }

    fn unit_formation(self) -> UnitFormation {
        match self {
            Self::CorpsOrFleet => UnitFormation::CorpsOrFleet,
            Self::ArmyOrArmada => UnitFormation::ArmyOrArmada,
        }
    }
}
pub fn grant_formation(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    value: Formation,
) -> Result<(), String> {
    let u = game.units.get(id).ok_or("missing formation unit")?;
    if !military(rules, u)
        || rules.units[u.kind.as_str()].domain == Domain::Air
        || rules.units[u.kind.as_str()].class == UnitClass::GiantDeathRobot
        || formation(game, id) >= value.size()
    {
        return Err("formation grant is unavailable for this unit".into());
    }
    game.systems.tactics.units.entry(id).or_default().formation = value.size();
    Ok(())
}
/// Clear one unguarded outpost. Entry and coastal raids share the same callbacks.
pub fn clear_outpost(_rules: &Ruleset, game: &mut Game, id: UnitId, plot: PlotId) -> bool {
    let Some(u) = game.units.get(id) else {
        return false;
    };
    let actor = u.owner;
    if game
        .players
        .get(actor)
        .is_none_or(|p| p.kind == PlayerKind::Barbarian)
    {
        return false;
    }
    crate::npc::clear_camp(game, plot, actor, id)
}

pub fn grant_free_promotion(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    count: u32,
) -> Result<(), String> {
    let u = game.units.get(id).ok_or("missing promotion unit")?;
    if count == 0 || promotion_choices(rules, u).is_empty() {
        return Err("unit cannot receive a free promotion".into());
    }
    let level = promotion_level(game, id);
    game.systems
        .tactics
        .promotion_levels
        .entry(id)
        .or_insert(level);
    let credits = game.systems.tactics.free_promotions.entry(id).or_default();
    *credits = credits.saturating_add(count);
    Ok(())
}
pub fn free_promotion_count(game: &Game, id: UnitId) -> u32 {
    game.systems
        .tactics
        .free_promotions
        .get(&id)
        .copied()
        .unwrap_or(0)
}
/// Ordinary capture transfers only builder/settler capabilities. Other civilians
/// have separate plunder, destruction, espionage or Great Person lifecycles.
pub fn capturable_civilian(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    game.units.get(id).is_some_and(|u| {
        u.kind != "spy"
            && u.kind != "trader"
            && civilian(rules, u)
            && rules
                .units
                .get(u.kind.as_str())
                .is_some_and(|d| d.can_found || d.can_improve)
            && !crate::trade::is_active_trader(game, id)
    })
}
pub fn maintenance_percent(game: &Game, id: UnitId) -> i32 {
    match formation(game, id) {
        2 => 150,
        3 => 200,
        _ => 100,
    }
}
pub fn formation_anti_air_bonus(game: &Game, id: UnitId) -> i32 {
    7 * i32::from(formation(game, id) > 1)
}

/// Stored promotion levels can differ from the number of granted abilities after a formation merge.
/// Missing state falls back only for legacy snapshots and synthetic fixtures.
pub fn promotion_level(game: &Game, id: UnitId) -> u32 {
    game.systems
        .tactics
        .promotion_levels
        .get(&id)
        .copied()
        .unwrap_or_else(|| game.units.get(id).map_or(0, |u| u.promotions.len() as u32))
}

fn hostile_entry_kind(rules: &Ruleset, mover: &Unit, target_kind: &str) -> bool {
    military(rules, mover)
        && target_kind != "spy"
        && target_kind != "trader"
        && rules.units.get(target_kind).is_some_and(|d| {
            d.class == UnitClass::Support
                || d.class == UnitClass::Civilian
                    && (d.can_found
                        || d.can_improve
                        || matches!(
                            target_kind,
                            "great_prophet" | "naturalist" | "archaeologist" | "rock_band"
                        ))
        })
}
/// Military movement can reach capture, retreat and airfield evacuation.
/// Other occupants and fortified sites still block entry independently.
pub fn hostile_entry_allowed(rules: &Ruleset, game: &Game, mover: UnitId, target: UnitId) -> bool {
    game.units
        .get(mover)
        .zip(game.units.get(target))
        .is_some_and(|(u, v)| hostile_entry_allowed_for(rules, game, u, target, v))
}

pub(crate) fn hostile_entry_allowed_for(
    rules: &Ruleset,
    game: &Game,
    u: &Unit,
    target: UnitId,
    v: &Unit,
) -> bool {
    crate::systems::is_at_war(game, u.owner, v.owner)
        && (!u.embarked
            || game
                .board
                .get(v.plot)
                .is_some_and(|p| !crate::query::is_water(p)))
        && !crate::cliffs::blocked_for(rules, game, u, v.plot)
        && (hostile_entry_kind(rules, u, &v.kind)
            || crate::air::blocking_surface_unit(rules, &u.kind)
                && game
                    .board
                    .get(v.plot)
                    .is_some_and(|p| !crate::query::is_water(p))
                && crate::air::grounded_at_airfield(rules, game, target, v))
}

pub fn hostile_entry_allowed_observed(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
    mover: UnitId,
    target: UnitId,
) -> bool {
    o.units
        .iter()
        .find(|(id, _)| *id == mover)
        .and_then(|(_, v)| v.owned.as_ref())
        .zip(o.units.iter().find(|(id, _)| *id == target).map(|(_, v)| v))
        .is_some_and(|(u, v)| observed_hostile_entry_for(rules, o, mover, u, v))
}

pub(crate) fn observed_hostile_entry_for(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
    mover: UnitId,
    unit: &Unit,
    target: &crate::visibility::UnitView,
) -> bool {
    o.known_players.get(&target.owner).is_some_and(|p| p.at_war)
        && (!unit.embarked
            || o.known_tiles
                .get(&target.plot)
                .is_some_and(|p| !crate::query::is_water(p)))
        && !crate::cliffs::observed_blocked(rules, o, mover, unit, target.plot)
        && (hostile_entry_kind(rules, unit, &target.kind)
            || target.grounded_at_airfield
                && crate::air::blocking_surface_unit(rules, &unit.kind)
                && o.known_tiles
                    .get(&target.plot)
                    .is_some_and(|p| !crate::query::is_water(p)))
}

fn targets_guarded_support(rules: &Ruleset, u: &Unit) -> bool {
    rules
        .unique_content
        .get(u.kind.as_str())
        .and_then(|d| d.replaces.as_deref())
        .unwrap_or(&u.kind)
        == "spec_ops"
        || rules
            .units
            .get(u.kind.as_str())
            .is_some_and(|d| matches!(d.class, UnitClass::AirFighter | UnitClass::AirBomber))
}
/// Ordinary attacks must engage the military defender protecting a support unit.
/// Spec Ops and fighter/bomber Priority Target permit selecting protected support.
pub fn support_attack_allowed(
    rules: &Ruleset,
    game: &Game,
    attacker: UnitId,
    target: UnitId,
) -> bool {
    let Some(u) = game.units.get(attacker) else {
        return false;
    };
    let Some(v) = game.units.get(target) else {
        return false;
    };
    !rules
        .units
        .get(v.kind.as_str())
        .is_some_and(|d| d.class == UnitClass::Support)
        || targets_guarded_support(rules, u)
        || !game.units.iter().any(|(_, guard)| {
            guard.owner == v.owner
                && guard.plot == v.plot
                && (!crate::bridges::deck(rules, game, v.plot)
                    || crate::bridges::deck_unit(rules, &guard.kind, guard.embarked)
                        == crate::bridges::deck_unit(rules, &v.kind, v.embarked))
                && military(rules, guard)
                && rules
                    .units
                    .get(guard.kind.as_str())
                    .is_some_and(|d| d.domain != Domain::Air)
        })
}
pub fn support_attack_allowed_observed(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
    attacker: UnitId,
    target: UnitId,
) -> bool {
    let Some(u) = o
        .units
        .iter()
        .find(|(id, _)| *id == attacker)
        .and_then(|(_, v)| v.owned.as_ref())
    else {
        return false;
    };
    let Some((_, v)) = o.units.iter().find(|(id, _)| *id == target) else {
        return false;
    };
    support_attack_allowed_view(rules, o, u, v)
}
/// Borrowed-view adapter for enumeration, which already holds both unit views.
fn support_attack_allowed_view(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
    u: &Unit,
    v: &crate::visibility::UnitView,
) -> bool {
    !rules
        .units
        .get(&v.kind)
        .is_some_and(|d| d.class == UnitClass::Support)
        || targets_guarded_support(rules, u)
        || !o.units.iter().any(|(_, guard)| {
            guard.owner == v.owner
                && guard.plot == v.plot
                && (!crate::bridges::observed_deck(rules, o, v.plot)
                    || crate::bridges::deck_unit(rules, &guard.kind, guard.embarked)
                        == crate::bridges::deck_unit(rules, &v.kind, v.embarked))
                && rules.units.get(&guard.kind).is_some_and(|d| {
                    d.domain != Domain::Air
                        && d.melee > 0
                        && !matches!(
                            d.class,
                            UnitClass::Civilian | UnitClass::Support | UnitClass::Religious
                        )
                })
        })
}
