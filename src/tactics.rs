//! Explicit approximate tactical choices; no native game dependency.
use crate::lifecycle::remove_unit;
use crate::{
    culture::{CombatResultDamage, record_stock_combat},
    environment::{FormationKind, HistoricMoment, historic_moment},
    fortifications::{self, FortifiedSiteId},
    ids::*,
    model::*,
    npc::city_state_assault_war_score::{self, UnitValue},
    query::{self, movement, movement::observed::Facts},
    rules::{Domain, FormationClass, Ruleset, UnitClass, UnitDef},
    visibility::{self, intelligence::PlayerEntityKnowledge},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TacticsState {
    /// The owner from whom each surviving captured civilian was taken.
    #[serde(default)]
    pub civilian_origins: BTreeMap<UnitId, PlayerId>,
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
    /// Land Military Strength last sampled during each owner's activation.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub land_military_strength: BTreeMap<PlayerId, i32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnitTactics {
    pub formation: u8,
    pub escort: Option<EscortMembership>,
    /// The compatibility anchor's position in the ordered formation.
    #[serde(default, skip_serializing_if = "escorts::anchor_first")]
    pub escort_anchor_index: usize,
    /// Whether the stock formation has spent movement this activation. The
    /// anchor stores the flag while linked, and a retained singleton keeps it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escort_has_moved: bool,
    /// Ordinary Move To is blocked until this formation restores movement.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved_into_zone_of_control: bool,
}
impl Default for UnitTactics {
    fn default() -> Self {
        Self {
            formation: 1,
            escort: None,
            escort_anchor_index: 0,
            escort_has_moved: false,
            moved_into_zone_of_control: false,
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
    /// Stable culture roster index for a standalone Great Person.
    GreatPerson(u32),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    PlunderTradeRoute {
        unit: UnitId,
        /// Identifies a hostile Trader on this plot. The order plunders all eligible Traders here.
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
pub(crate) use escorts::Plan as EscortPlan;
pub(crate) use escorts::unlink as unlink_escort;
pub(crate) use escorts::{
    EscortGroup, active_group as active_escort, compatible_members as compatible_escort_members,
    group_from as escort_group_from, lends_movement as grants_escort_movement,
    linked as is_escorted, mark_movement as mark_escort_movement, moved_into_zone_of_control,
    movement_marked as escort_movement_marked, participants as movement_participants,
    set_zone_of_control_stop, shared_movement as escort_movement_allowance,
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
fn command_player(game: &Game, actor: PlayerId) -> Result<&Player, String> {
    let p = game.players.get(actor).ok_or("unknown player")?;
    if !p.alive {
        return Err("player eliminated".into());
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
    command_player(game, actor)?;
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

pub(crate) fn prepare_escort(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    command: &Command,
) -> Result<EscortPlan, String> {
    command_player(game, actor)?;
    EscortPlan::prepare(rules, game, actor, command)
        .ok_or_else(|| "tactical prerequisites unmet".into())
}

pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    let p = command_player(game, actor)?;
    let valid = match cmd {
        Command::PlunderTradeRoute { unit, route } => {
            crate::trade::validate_plunder(rules, game, actor, *unit, *route).is_ok()
        }
        Command::Paradrop { unit, to } => {
            return prepare_paradrop(rules, game, actor, *unit, *to).map(|_| ());
        }
        Command::Jump { unit, to } => {
            return prepare_jump(rules, game, actor, *unit, *to).map(|_| ());
        }
        Command::Engineer { unit, work } => {
            engineers::prepare_for_player(rules, game, actor, p, *unit, work).is_some()
        }
        Command::CoastalRaid { unit, plot, target } => {
            return coastal::prepare(rules, game, actor, *unit, *plot, target).map(|_| ());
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
            FormationPlan::prepare(rules, game, actor, p, *unit, *other).is_some()
        }
        Command::LinkEscort { .. }
        | Command::LinkEscortFrom { .. }
        | Command::UnlinkEscort { .. } => EscortPlan::prepare(rules, game, actor, cmd).is_some(),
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
    let result = match cmd {
        Command::PlunderTradeRoute { unit, route } => {
            prepare_trade_plunder(rules, game, actor, unit, route)
                .map(|plan| apply_trade_plunder(rules, game, plan))
        }
        Command::Jump { unit, to } => {
            prepare_jump(rules, game, actor, unit, to).map(|plan| plan.apply(rules, game))
        }
        Command::Paradrop { unit, to } => prepare_paradrop(rules, game, actor, unit, to)
            .map(|plan| apply_paradrop(rules, game, plan)),
        Command::CityRangedAttack { .. } | Command::DistrictRangedAttack { .. } => {
            prepare_defensive_strike(rules, game, actor, &cmd).map(|plan| plan.apply(rules, game))
        }
        Command::CoastalRaid { unit, plot, target } => {
            prepare_coastal_raid(rules, game, actor, unit, plot, &target)
                .map(|plan| plan.apply(rules, game))
        }
        Command::CaptureCivilian { unit, target } => {
            prepare_civilian_capture(rules, game, actor, unit, target)
                .map(|plan| plan.apply(rules, game, actor))
        }
        Command::FormFormation { unit, other } => {
            prepare_formation(rules, game, actor, unit, other).map(|plan| plan.apply(rules, game))
        }
        Command::LinkEscort { .. }
        | Command::LinkEscortFrom { .. }
        | Command::UnlinkEscort { .. } => {
            prepare_escort(rules, game, actor, &cmd).map(|plan| plan.apply(rules, game))
        }
        Command::Engineer { unit, work } => prepare_engineer_work(rules, game, actor, unit, &work)
            .map(|plan| plan.apply(rules, game)),
        Command::Promote { unit, promotion } => {
            prepare_promotion(rules, game, actor, unit, &promotion)
                .map(|plan| plan.apply(rules, game))
        }
        Command::Pillage { .. } | Command::Repair { .. } => {
            prepare_infrastructure_action(rules, game, actor, &cmd)
                .map(|plan| plan.apply(rules, game))
        }
    };
    result.unwrap_or_else(|error| vec![error])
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
    command_player(game, actor)?;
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
            + crate::engine::terrain_and_fortification_defense(
                rules,
                game,
                target,
                crate::engine::TerrainDefense::FortifiedSite,
            )
            + crate::diplomacy::defensive_unit_bonus(game, owner, plot);
        let mut events = Vec::new();
        let roll = roll_damage_base(&mut game.rng.gameplay);
        let damage = CombatDamageRoll::from_strengths(strength, defense, roll).against_unit();
        let lost = hp <= damage;
        let defender_value = (rules.id == crate::content::STOCK_RULESET_ID && lost).then(|| {
            let unit = game.units.get(target).unwrap();
            UnitValue::snapshot(rules, game, target, unit)
        });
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
        let defender = game.units.get_mut(target).unwrap();
        defender.hp -= damage;
        crate::unit_orders::wake_sentry_after_defense(rules, defender);
        let killed = if lost {
            crate::engine::defeat::resolve(
                rules,
                game,
                target,
                &crate::engine::defeat::Killer::city(actor),
                &mut events,
            )
        } else {
            let xp = experience_gain(rules, game, target, Experience::CityDefense);
            let shared_gain = shared.map_or(0, |r| {
                shared_experience_gain(rules, game, r.unit, Experience::CityDefense)
            });
            award_experience(game, target, xp);
            crate::civilization::enkidu::share_xp(game, shared, shared_gain);
            false
        };
        match site {
            FortifiedSiteId::City(city) => {
                // Older snapshots may only record whether the city fired.
                let first_shot = game.systems.tactics.city_attacks.insert(city);
                *game
                    .systems
                    .tactics
                    .city_attack_counts
                    .entry(city)
                    .or_insert(u32::from(!first_shot)) += 1;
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
        if let Some(value) = defender_value.filter(|_| killed) {
            city_state_assault_war_score::record_combat(
                game,
                actor,
                owner,
                None,
                Some(value),
                None,
            );
        }
        record_stock_combat(
            game,
            plot,
            [actor, owner],
            [
                CombatResultDamage::ZERO,
                CombatResultDamage::unit(hp, damage),
            ],
        );
        use crate::diplomacy::BattleParticipant;
        crate::diplomacy::record_stock_battle(
            rules,
            game,
            plot,
            BattleParticipant::District(actor),
            BattleParticipant::Unit { owner, killed },
            false,
        );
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
        PillageTarget::Outpost
        | PillageTarget::TribalVillage
        | PillageTarget::Civilian(_)
        | PillageTarget::GreatPerson(_) => {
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
        PillageTarget::District => game
            .districts
            .get_mut(district.unwrap())
            .unwrap()
            .set_pillaged(!repair),
        PillageTarget::Building(k) => {
            let district = district.unwrap();
            if repair {
                game.districts
                    .get_mut(district)
                    .unwrap()
                    .buildings
                    .set_pillaged(k, false);
            } else {
                pillage_building(rules, game, district, k);
            }
        }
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
    reward: Plunder,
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
    spend_pillage_movement(rules, game, unit, effects.movement_cost);
    let bonus = crate::civilization::complete::pillage_bonus(rules, game, unit, &pillage.family);
    let (mut reward, healing) = pillage::scale_reward(
        rules,
        game,
        actor,
        pillage.reward,
        pillage.damage.district_target(),
    );
    reward += bonus;
    crate::civilization::enkidu::share_plunder(rules, game, effects.shared, reward, healing);
    let player = game.players.get_mut(actor).unwrap();
    player.gold.add_yield_cents(i64::from(reward.gold));
    player.faith.credit(&rules.id, reward.faith);
    crate::research::credit_direct_yields(rules, game, actor, reward.science, reward.culture);
    let u = game.units.get_mut(unit).unwrap();
    u.hp = u.hp.saturating_add(healing).min(100);
    crate::npc::on_pillage(rules, game, unit);
}

fn spend_pillage_movement(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    cost: crate::MovementPoints,
) {
    let u = game.units.get_mut(unit).unwrap();
    let fortified_turns = u.fortified_turns;
    u.preserve_legacy_recovery_eligibility();
    u.mark_activity();
    if rules.id == crate::content::STOCK_RULESET_ID {
        u.fortified_turns = fortified_turns;
    }
    u.movement = u.movement.spend(cost);
}
/// No recipient means the civilian is removed without a replacement.
pub(crate) fn resolve_hostile_civilian_loss(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    capture: Option<(PlayerId, UnitId)>,
    events: &mut Vec<String>,
) {
    let unit = game.units.get(id).unwrap();
    let owner = unit.owner;
    let authored_founding_unit = rules.id != crate::content::STOCK_RULESET_ID
        && unit.hp > 0
        && rules.units[unit.kind.as_str()].can_found;
    let stock_defeat = if let Some((recipient, captor)) = capture {
        let (replacement, defeated) =
            crate::engine::replace_captured_civilian(rules, game, id, recipient);
        if let Some(replacement) = replacement {
            crate::npc::record_captive(rules, game, captor, replacement);
            events.push("civilian captured".into());
        } else {
            events.push(
                "hostile civilian removed because the replacement could not be placed".into(),
            );
        }
        defeated
    } else {
        crate::lifecycle::destroy_unit(rules, game, id)
    };

    let authored_defeat = authored_founding_unit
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
        });
    if authored_defeat {
        crate::lifecycle::eliminate_player(rules, game, owner);
    }
    if stock_defeat || authored_defeat {
        let last_unit = if stock_defeat { "unit" } else { "Settler" };
        events.push(format!(
            "Player {} defeated after losing their last {last_unit}",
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
    let (actor, plot, land, embarked) = (
        u.owner,
        u.plot,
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
    if capture {
        on_hostile_unit_entry(rules, game, id, &mut events);
    }
    events
}

pub(crate) fn resolve_stock_movement_entry(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    plot: PlotId,
    events: &mut Vec<String>,
) {
    let captor = active_escort(rules, game, id)
        .and_then(|group| {
            group.ordered_members().find(|&member| {
                game.units
                    .get(member)
                    .is_some_and(|unit| military(rules, unit))
            })
        })
        .unwrap_or(id);
    let unit = game.units.get(captor).unwrap();
    let surface = crate::bridges::deck(rules, game, plot)
        .then(|| crate::bridges::deck_unit(rules, &unit.kind, unit.embarked));
    resolve_stock_hostile_entry(
        rules,
        game,
        captor,
        plot,
        surface,
        |rules, _, _, unit| stock_movement_noncombat_unit(rules, unit),
        events,
    );
}

fn stock_movement_noncombat_unit(rules: &Ruleset, unit: &Unit) -> bool {
    unit.kind == "great_prophet"
        || matches!(
            query::OccupancyLayer::for_unit(rules, &unit.kind, unit.embarked),
            Some(query::OccupancyLayer::Civilian | query::OccupancyLayer::Support)
        )
}

pub(crate) fn resolve_stock_hostile_entry(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    plot: PlotId,
    surface: Option<bool>,
    is_noncombat: impl Fn(&Ruleset, &Game, UnitId, &Unit) -> bool,
    events: &mut Vec<String>,
) {
    let Some(unit) = game.units.get(id).filter(|unit| military(rules, unit)) else {
        return;
    };
    sweep_stock_hostile_entry(
        rules,
        game,
        StockEntryCaptor {
            owner: unit.owner,
            id,
            forced_retreat: false,
        },
        plot,
        surface,
        is_noncombat,
        events,
    );
}

pub(crate) fn resolve_stock_forced_retreat_entry(
    rules: &Ruleset,
    game: &mut Game,
    (owner, id): (PlayerId, UnitId),
    plot: PlotId,
    is_noncombat: impl Fn(&Ruleset, &Game, UnitId, &Unit) -> bool,
    events: &mut Vec<String>,
) {
    if game
        .units
        .get(id)
        .is_some_and(|unit| !military(rules, unit))
    {
        return;
    }
    sweep_stock_hostile_entry(
        rules,
        game,
        StockEntryCaptor {
            owner,
            id,
            forced_retreat: true,
        },
        plot,
        None,
        is_noncombat,
        events,
    );
}

struct StockEntryCaptor {
    owner: PlayerId,
    id: UnitId,
    forced_retreat: bool,
}

fn sweep_stock_hostile_entry(
    rules: &Ruleset,
    game: &mut Game,
    captor: StockEntryCaptor,
    plot: PlotId,
    surface: Option<bool>,
    is_noncombat: impl Fn(&Ruleset, &Game, UnitId, &Unit) -> bool,
    events: &mut Vec<String>,
) {
    let actor = captor.owner;
    for occupant in game
        .main_plot_occupants_in_entry_order(rules, plot)
        .into_iter()
        .rev()
    {
        match occupant {
            MainPlotOccupant::GreatPerson(index) => {
                let index = index as usize;
                let person = &game.systems.culture.people[index];
                let crate::culture::PersonLocation::OnMap {
                    plot: current,
                    embarked,
                    ..
                } = person.location
                else {
                    continue;
                };
                if person.charges > 0
                    && current == plot
                    && crate::systems::is_at_war(game, actor, person.owner)
                    && surface.is_none_or(|land| {
                        land == (!crate::culture::person_is_admiral(person) && !embarked)
                    })
                {
                    crate::culture::displace_hostile_person(rules, game, index, plot, events);
                }
            }
            MainPlotOccupant::Unit(target) => {
                // Capture and elimination can remove later residents from this scan.
                let Some(victim) = game.units.get(target).filter(|victim| {
                    victim.hp > 0
                        && victim.plot == plot
                        && surface.is_none_or(|land| {
                            land == crate::bridges::deck_unit(rules, &victim.kind, victim.embarked)
                        })
                        && crate::systems::is_at_war(game, actor, victim.owner)
                        && is_noncombat(rules, game, target, victim)
                }) else {
                    continue;
                };
                if capturable_civilian(rules, game, target) {
                    resolve_stock_entry_capture(rules, game, (actor, captor.id), target, events);
                } else if civilian_retreat::eligible_kind(rules, &victim.kind) {
                    crate::culture::displace_stock_civilian(rules, game, target, events);
                } else if !captor.forced_retreat
                    && rules.units[victim.kind.as_str()].class == UnitClass::Support
                {
                    destroy_hostile_support(rules, game, captor.id, target, events);
                } else {
                    if captor.forced_retreat {
                        crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, target);
                    } else {
                        resolve_hostile_civilian_loss(rules, game, target, None, events);
                    }
                    events.push("hostile noncapturable unit destroyed".into());
                }
            }
        }
    }
}

fn on_hostile_unit_entry(rules: &Ruleset, game: &mut Game, id: UnitId, events: &mut Vec<String>) {
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let Some(unit) = game
        .units
        .get(id)
        .filter(|unit| military(rules, unit) && !unit.embarked)
    else {
        return;
    };
    let (actor, plot) = (unit.owner, unit.plot);
    let deck = crate::bridges::deck(rules, game, plot);
    let land = crate::bridges::deck_unit(rules, &unit.kind, unit.embarked);
    events.extend(crate::culture::on_hostile_person_entry_on_surface(
        rules,
        game,
        actor,
        plot,
        deck.then_some(land),
    ));
    let destroyed: Vec<_> = game
        .units
        .iter()
        .filter(|(_, v)| {
            v.plot == plot
                && (!deck || land == crate::bridges::deck_unit(rules, &v.kind, v.embarked))
                && crate::systems::is_at_war(game, actor, v.owner)
                && (rules
                    .units
                    .get(v.kind.as_str())
                    .is_some_and(|d| d.class == UnitClass::Support)
                    || !stock
                        && matches!(
                            v.kind.as_str(),
                            "naturalist" | "archaeologist" | "rock_band"
                        ))
        })
        .map(|(id, _)| id)
        .collect();
    for target in destroyed {
        if rules.units[game.units.get(target).unwrap().kind.as_str()].class == UnitClass::Support {
            destroy_hostile_support(rules, game, id, target, events);
        } else {
            remove_unit(rules, game, target);
            events.push("hostile noncapturable unit destroyed".into());
        }
    }
    let targets: Vec<_> = game
        .units
        .iter()
        .filter(|(target, v)| {
            v.plot == plot
                && (!stock || v.hp > 0)
                && (!deck || land == crate::bridges::deck_unit(rules, &v.kind, v.embarked))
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
        if stock {
            resolve_stock_entry_capture(rules, game, (actor, id), target, events);
            continue;
        }
        let civilian_slot_occupied = game.units.iter().any(|(_, u)| {
            u.owner == actor
                && u.plot == plot
                && civilian(rules, u)
                && (!deck || land == crate::bridges::deck_unit(rules, &u.kind, u.embarked))
        });
        resolve_entry_capture(
            rules,
            game,
            (actor, id),
            target,
            civilian_slot_occupied,
            events,
        );
    }
}

fn resolve_stock_entry_capture(
    rules: &Ruleset,
    game: &mut Game,
    captor: (PlayerId, UnitId),
    target: UnitId,
    events: &mut Vec<String>,
) {
    let allowed = stock_capture_formation_allows(rules, game, captor.1, target);
    resolve_hostile_civilian_loss(rules, game, target, allowed.then_some(captor), events);
    if !allowed {
        events.push("hostile civilian removed because the replacement could not be placed".into());
    }
}

fn stock_capture_formation_allows(
    rules: &Ruleset,
    game: &Game,
    captor: UnitId,
    target: UnitId,
) -> bool {
    let members = |id| {
        movement_participants(game, id).filter_map(|member| {
            let unit = game.units.get(member).filter(|unit| unit.hp > 0)?;
            Some((member, rules.units[unit.kind.as_str()].formation_class()))
        })
    };
    let captor_members: Vec<_> = members(captor).collect();
    if captor_members.len() < 2 {
        return true;
    }
    if game.units.get(captor).unwrap().plot != game.units.get(target).unwrap().plot {
        return false;
    }

    // The stock admission check compares the full owner-local ID across owners.
    let victim_id = game.units.stock_owner_unit_id(target);
    captor_members.iter().all(|&(member, class)| {
        if victim_id.is_some_and(|id| game.units.stock_owner_unit_id(member) == Some(id)) {
            return false;
        }
        class != FormationClass::Air
            && members(target).all(|(_, victim_class)| {
                victim_class != FormationClass::Air && victim_class != class
            })
    })
}

fn resolve_entry_capture(
    rules: &Ruleset,
    game: &mut Game,
    captor: (PlayerId, UnitId),
    target: UnitId,
    civilian_slot_occupied: bool,
    events: &mut Vec<String>,
) {
    resolve_hostile_civilian_loss(
        rules,
        game,
        target,
        (!civilian_slot_occupied).then_some(captor),
        events,
    );
    if civilian_slot_occupied {
        events.push("hostile civilian removed: civilian slot occupied".into());
    }
}

fn destroy_hostile_support(
    rules: &Ruleset,
    game: &mut Game,
    captor: UnitId,
    target: UnitId,
    events: &mut Vec<String>,
) {
    let killer = crate::engine::defeat::Killer::unit(game, captor);
    let victim = game.units.get_mut(target).unwrap();
    let (owner, plot) = (victim.owner, victim.plot);
    victim.hp = 0;
    crate::diplomacy::record_battle(
        rules,
        game,
        killer.actor,
        owner,
        crate::diplomacy::BattleLocation::Plot(plot),
        false,
        true,
    );
    crate::engine::defeat::resolve(rules, game, target, &killer, events);
    events.push("hostile noncapturable unit destroyed".into());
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
pub(crate) mod borrowed;
mod engineer_scopes;
pub(crate) mod local_actions;
mod observation;
pub(crate) use observation::{
    attack_availability, attack_options, attack_options_with_entities, attack_sight,
};
pub use observation::{concealed, reveals_concealed};
mod cities;
pub(crate) use cities::{
    city_defense_for_threat, city_defense_in_combat,
    formation_strength as formation_strength_bonus, garrisoned_district_base_strength,
    historical_district_base_strength, sample_district_defense,
};
pub use cities::{city_defense_strength, city_ranged_strength, formation_base_strength};
mod experience;
pub use experience::{
    Experience, experience_gain, inherited_experience_percent, shared_experience_gain,
    training_experience_percent, training_movement_bonus,
};
pub(crate) use experience::{
    ReconDiscovery, award_experience, award_experience_to_next_promotion,
    award_recon_discovery_experience, award_stock_city_training_experience,
    award_stock_unit_creation_experience, completed_unit_training, record_training_experience,
    stock_upgrade_experience_modifier, training_movement_instruction, unit_experience_strength,
};
pub(crate) mod pillage;
pub(crate) use pillage::{Plan as InfrastructurePlan, prepare as prepare_infrastructure_action};
pub use pillage::{Plunder, pillage_reward, plunder, scaled_pillage_amount};
mod repair;
pub use repair::{RepairTarget, complete_repair, repair_candidates, repair_cost, validate_repair};
pub(crate) use repair::{pillage_building, repair_building_prerequisites_met};
mod coastal;
pub(crate) use coastal::{Plan as CoastalRaidPlan, prepare as prepare_coastal_raid};
mod civilian_actions;
pub(crate) mod civilian_retreat;
pub(crate) use civilian_actions::{
    CapturePlan as CivilianCapturePlan, prepare_capture as prepare_civilian_capture,
    stock_escort_can_enter_civilian_tile, stock_replacement_slot_open,
};
mod engineers;
pub(crate) use engineers::{Plan as EngineerPlan, prepare as prepare_engineer_work};
mod promotions;
pub(crate) use promotions::available_choices as available_promotions;
pub(crate) use promotions::ready as promotion_ready;
pub use promotions::{PROMOTIONS, PromotionDef, PromotionId, PromotionSet, promotion_choices};
pub(crate) use promotions::{Plan as PromotionPlan, prepare as prepare_promotion};
mod combat;
pub use combat::*;
mod military_strength;
pub(crate) use military_strength::sample_stock_land_military_strength;
pub use military_strength::stock_land_military_strength;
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
    if let Some(v) = game.units.relocate(unit, to) {
        v.mark_activity();
        v.embarked = embarked;
        v.movement = remaining;
    }
}
pub(crate) fn promotion_level_valid(
    rules: &Ruleset,
    kind: &UnitKind,
    selected: &PromotionSet,
    formation_size: u8,
    level: u32,
) -> bool {
    // A formation can inherit a level even if an ordered promotion grant fails.
    let max_level = if formation_size > 1 {
        promotions::formation_level_limit(rules, kind, selected)
    } else {
        selected.len()
    };
    level as usize <= max_level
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
                !promotion_level_valid(rules, &u.kind, &u.promotions, formation(game, *id), *level)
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VisibleDistrict {
    pub layout: crate::model::DistrictLayout,
    #[serde(default)]
    pub construction: crate::production::ConstructionStatus,
    pub city: CityId,
    pub plot: PlotId,
    pub kind: crate::model::DistrictKind,
    pub pillaged: bool,
}

fn authored_jump_destinations<'a>(
    geometry: crate::hex::HexGeometry,
    from: PlotId,
    tile: impl Fn(PlotId) -> Option<&'a Plot>,
) -> impl Iterator<Item = PlotId> {
    geometry
        .neighbors(from)
        .into_iter()
        .filter(move |&plot| tile(plot).is_some_and(|tile| tile.terrain == Terrain::Mountain))
        .flat_map(move |plot| geometry.neighbors(plot))
        .filter(move |&plot| geometry.distance(from, plot) == Some(2))
}

#[derive(Clone, Copy)]
enum PlacementView<'a> {
    Actual,
    Disclosed(Option<&'a PlayerEntityKnowledge>),
}

fn direct_placement_units<'a>(
    rules: &'a Ruleset,
    facts: Facts<'a>,
    plot: PlotId,
    view: PlacementView<'a>,
) -> impl Iterator<Item = (PlayerId, &'a UnitDef)> + 'a {
    facts
        .game
        .units
        .ids_at_plot_in_entry_order(plot)
        .into_iter()
        .filter_map(move |id| {
            let unit = facts.game.units.get(id)?;
            let (owner, kind, hp) = match view {
                PlacementView::Disclosed(sightings) if unit.owner != facts.actor => {
                    if let Some(sightings) = sightings {
                        let known = sightings
                            .units
                            .current(id)
                            .filter(|known| known.plot == plot)?;
                        (known.owner, known.kind.as_str(), known.hp)
                    } else {
                        if !visibility::unit_visible(rules, facts.game, facts.actor, id) {
                            return None;
                        }
                        (unit.owner, unit.kind.as_str(), unit.hp)
                    }
                }
                _ => (unit.owner, unit.kind.as_str(), unit.hp),
            };
            let definition = rules.units.get(kind)?;
            (hp > 0
                && definition.class != UnitClass::Religious
                && kind != "spy"
                && !crate::trade::is_trader(kind))
            .then_some((owner, definition))
        })
}

fn direct_placement_residents<'a>(
    rules: &'a Ruleset,
    facts: Facts<'a>,
    plot: PlotId,
    view: PlacementView<'a>,
) -> impl Iterator<Item = (PlayerId, FormationClass)> + 'a {
    direct_placement_units(rules, facts, plot, view)
        .map(|(owner, definition)| (owner, definition.formation_class()))
        .chain(
            query::great_person_occupants(facts.game, move |at| at == plot)
                .map(|resident| (resident.owner, FormationClass::Civilian)),
        )
}

fn direct_placement_blocked(
    actor: PlayerId,
    class: FormationClass,
    (resident_owner, resident_class): (PlayerId, FormationClass),
) -> bool {
    resident_owner != actor || resident_class == class
}

const GIANT_DEATH_ROBOT_JUMP_RANGE: u32 = 5;

struct StockJump<'a> {
    rules: &'a Ruleset,
    facts: Facts<'a>,
    id: UnitId,
    unit: &'a Unit,
    definition: &'a UnitDef,
    capabilities: query::MovementCapabilities,
}

impl<'a> StockJump<'a> {
    fn ready(
        rules: &'a Ruleset,
        facts: Facts<'a>,
        id: UnitId,
        unit: &'a Unit,
        view: PlacementView<'a>,
    ) -> Option<Self> {
        if unit.movement < crate::readiness::individual_allowance(rules, facts.game, id) {
            return None;
        }
        let controlled = match view {
            PlacementView::Actual => movement::formation_in_zone_of_control(rules, facts.game, id),
            PlacementView::Disclosed(sightings) => movement::observed_formation_in_zone_of_control(
                rules,
                facts,
                id,
                sightings.is_some(),
            ),
        };
        if controlled {
            return None;
        }
        Some(Self {
            rules,
            facts,
            id,
            unit,
            definition: rules.units.get_kind(&unit.kind)?,
            capabilities: facts.capabilities(rules, id)?,
        })
    }

    fn landing(&self, to: PlotId, view: PlacementView<'a>) -> Option<bool> {
        let Self {
            rules,
            facts,
            id,
            unit,
            definition,
            capabilities,
        } = *self;
        if !facts.visible(to)
            || !facts
                .game
                .board
                .distance(unit.plot, to)
                .is_some_and(|distance| distance <= GIANT_DEATH_ROBOT_JUMP_RANGE)
        {
            return None;
        }
        let (tile, passable) = match view {
            PlacementView::Actual => (
                facts.game.board.get(to)?,
                crate::geography::passable(facts.game, to),
            ),
            PlacementView::Disclosed(_) => (
                facts.tile(to)?,
                facts
                    .wonder(to)
                    .is_none_or(|kind| crate::geography::definition(kind).passable),
            ),
        };
        let on_deck = definition.domain == Domain::Land
            && match view {
                PlacementView::Actual => crate::bridges::deck(rules, facts.game, to),
                PlacementView::Disclosed(_) => facts.deck(rules, to),
            };
        if !passable
            || !on_deck && !query::terrain_entry_allowed(&capabilities, tile)
            || !movement::territorial_entry_allowed(rules, facts.game, id, tile.owner)
            || facts.foreign_city(to, matches!(view, PlacementView::Disclosed(Some(_))))
            || movement::defensible_district_on_tile(rules, facts.game, tile)
                .filter(|district| district.plot == to)
                .is_some_and(|district| {
                    facts.game.cities.get(district.city).is_some_and(|city| {
                        city.owner != facts.actor
                            && (!facts.at_war(city.owner)
                                || crate::production::district_operational(district))
                    })
                })
        {
            return None;
        }

        let mut residents = direct_placement_residents(rules, facts, to, view);
        if residents.next().is_some_and(|resident| {
            direct_placement_blocked(facts.actor, definition.formation_class(), resident)
        }) || residents.any(|(owner, _)| owner != facts.actor)
        {
            return None;
        }
        Some(crate::bridges::embarked_on(
            definition.domain,
            query::is_water(tile),
            || on_deck,
        ))
    }
}

pub(crate) struct JumpPlan {
    unit: UnitId,
    to: PlotId,
    embarked: bool,
}

pub(crate) fn prepare_jump(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    to: PlotId,
) -> Result<JumpPlan, String> {
    let player = command_player(game, actor)?;
    let state = game
        .units
        .get(unit)
        .filter(|state| state.owner == actor && state.hp > 0 && !state.movement.is_empty())
        .ok_or("tactical prerequisites unmet")?;
    let invalid = || "tactical prerequisites unmet".to_owned();
    if !gdr_upgrade(rules, game, unit, "cybernetics") {
        return Err(invalid());
    }
    let embarked = if rules.id == crate::content::STOCK_RULESET_ID {
        let facts = Facts {
            game,
            actor,
            player,
        };
        StockJump::ready(rules, facts, unit, state, PlacementView::Actual)
            .and_then(|jump| jump.landing(to, PlacementView::Actual))
            .ok_or_else(invalid)?
    } else {
        if !player.discovered.contains(&to)
            || !authored_jump_destinations(game.board.geometry(), state.plot, |plot| {
                game.board.get(plot)
            })
            .any(|plot| plot == to)
            || !query::can_enter(rules, game, unit, to)
        {
            return Err(invalid());
        }
        crate::bridges::embarked_after(rules, game, state, to)
    };
    Ok(JumpPlan { unit, to, embarked })
}

impl JumpPlan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        detach_unit(rules, game, self.unit);
        update_recovery_after_action(game, self.unit);
        let unit = game
            .units
            .relocate(self.unit, self.to)
            .expect("prepared unit");
        unit.mark_activity();
        unit.embarked = self.embarked;
        unit.movement = crate::MovementPoints::ZERO;
        let mut events = if rules.id == crate::content::STOCK_RULESET_ID {
            on_unit_enter_without_capture(rules, game, self.unit)
        } else {
            on_unit_enter(rules, game, self.unit)
        };
        cleanup(game);
        events.push("tactical action completed".into());
        events
    }
}

/// Stock cumulative XP thresholds for successive choices (15, 45, 90, 150, ...).
pub fn experience_required(already_selected: usize) -> u32 {
    let n = already_selected as u128 + 1;
    u32::try_from(15u128.saturating_mul(n).saturating_mul(n + 1) / 2).unwrap_or(u32::MAX)
}

pub(crate) fn experience_threshold(game: &Game, earned_level: u32) -> u32 {
    let standard = experience_required(earned_level as usize);
    if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        return standard;
    }
    let scaled = u64::from(standard) * u64::from(crate::environment::speed_percent(game)) / 100;
    u32::try_from(scaled.max(1)).unwrap_or(u32::MAX)
}

/// Keep the strongest eligible unit stats from production, purchase and upgrades.
pub fn on_unit_created(rules: &Ruleset, game: &mut Game, id: UnitId) {
    cities::record_unit_strength(rules, game, id);
}

/// Whether a direct pillage that reaches this district selects the building.
pub fn can_pillage_building(rules: &Ruleset, district: &District, building: &str) -> bool {
    matches!(
        pillage::direct_district_target(rules, district),
        Some(PillageTarget::Building(selected)) if selected == building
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
    let player = command_player(game, actor)?;
    FormationPlan::prepare(rules, game, actor, player, survivor, consumed)
        .ok_or_else(|| "tactical prerequisites unmet".into())
}

impl FormationPlan {
    fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        player: &Player,
        survivor: UnitId,
        consumed: UnitId,
    ) -> Option<Self> {
        let own = |id| game.units.get(id).filter(|u| u.owner == actor && u.hp > 0);
        let first = own(survivor)?;
        let second = own(consumed)?;
        let definition = rules.units.get(first.kind.as_str())?;
        let domain = definition.domain;
        let stock = rules.id == crate::content::STOCK_RULESET_ID;
        if survivor == consumed
            || first.movement.is_empty()
            || first.kind != second.kind
            || !military(rules, first)
            || domain == Domain::Air
            || definition.class == UnitClass::GiantDeathRobot
            || stock && definition.class == UnitClass::NavalCarrier
            || player.kind == PlayerKind::CityState
            || crate::diplomacy::is_levied_unit(game, survivor)
            || crate::diplomacy::is_levied_unit(game, consumed)
            || game
                .board
                .distance(first.plot, second.plot)
                .is_none_or(|d| d > 1 || stock && d == 0)
        {
            return None;
        }
        let rank = match (formation(game, survivor), formation(game, consumed)) {
            (1, 1) => Formation::CorpsOrFleet,
            (1, 2) | (2, 1) => Formation::ArmyOrArmada,
            _ => return None,
        };
        let civic = crate::civilization::complete::formation_civic(
            rules,
            player,
            domain == Domain::Sea,
            rank.size(),
        );
        player.civics.contains(civic).then_some(Self {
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
        let stock = rules.id == crate::content::STOCK_RULESET_ID;
        let threshold = experience_threshold(game, level);
        let source = game.units.get(consumed).unwrap();
        let promotions = source.promotions.clone();
        let abilities = source.permanent_abilities.clone();
        let (hp, experience, charges) = (source.hp, source.experience, source.charges);
        let dest = game.units.get_mut(survivor).unwrap();
        promotions::inherit_formation_promotions(rules, dest, &promotions);
        for (ability, amount) in abilities {
            let amount = if stock {
                if amount <= 0 {
                    continue;
                }
                experience::stock_ability_grant(ability)
            } else {
                amount
            };
            dest.permanent_abilities.entry(ability).or_insert(amount);
        }
        dest.experience = dest.experience.max(experience).min(threshold);
        if stock {
            // XP readiness is derived from the merged total and earned level.
            dest.promotion_ready = false;
        }
        dest.hp = (dest.hp + hp + 1) / 2;
        dest.charges = dest.charges.max(charges);
        dest.movement = crate::MovementPoints::ZERO;
        game.systems
            .tactics
            .promotion_levels
            .insert(survivor, level);
        crate::civilization::complete::merge_unit_effects(game, survivor, consumed, false);
        crate::geography::merge_unit_effects(game, survivor, consumed);
        if stock {
            escorts::detach_formation_target(rules, game, consumed);
        }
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
    set_formation(rules, game, id, value.size());
    Ok(())
}

pub(crate) fn set_formation(rules: &Ruleset, game: &mut Game, id: UnitId, size: u8) {
    let owner = if let Some(unit) = game.units.get(id) {
        game.systems.tactics.units.entry(id).or_default().formation = size;
        unit.owner
    } else {
        let unit = game.units.unplaced_mut(id).expect("formation unit exists");
        unit.formation = match size {
            1 => UnitFormation::Single,
            2 => UnitFormation::CorpsOrFleet,
            3 => UnitFormation::ArmyOrArmada,
            _ => unreachable!("invalid formation size"),
        };
        unit.owner
    };
    crate::research_boosts::mark(game, owner, crate::research_boosts::Source::Units);
    crate::research_boosts::formation_changed(rules, game, owner, size);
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
/// Ordinary capture applies to Builders, Settlers and equivalent authored civilians.
/// Other civilians have separate plunder, destruction, espionage or Great Person lifecycles.
pub fn capturable_civilian(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    game.units.get(id).is_some_and(|u| {
        capturable_civilian_kind(rules, u.kind.as_str())
            && !crate::trade::is_active_trader(game, id)
    })
}

pub(crate) fn capturable_civilian_kind(rules: &Ruleset, kind: &str) -> bool {
    if rules.id == crate::content::STOCK_RULESET_ID {
        return matches!(kind, "builder" | "settler");
    }
    !matches!(kind, "archaeologist" | "spy" | "trader")
        && rules
            .units
            .get(kind)
            .is_some_and(|d| d.class == UnitClass::Civilian && (d.can_found || d.can_improve))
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

pub(crate) fn hostile_entry_allowed_on_surface(
    rules: &Ruleset,
    mover: &Unit,
    arrives_embarked: bool,
    target: (&str, bool),
) -> bool {
    if rules.id == crate::content::STOCK_RULESET_ID && arrives_embarked {
        return military(rules, mover)
            && capturable_civilian_kind(rules, target.0)
            && civilian_actions::stock_capture_transition_allowed(
                mover.embarked,
                arrives_embarked,
                target.1,
            );
    }
    (!mover.embarked || !arrives_embarked) && hostile_entry_kind(rules, mover, target.0)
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
    let arrives_embarked = crate::bridges::embarked_after(rules, game, u, v.plot);
    crate::systems::is_at_war(game, u.owner, v.owner)
        && !crate::cliffs::blocked_for(rules, game, u, v.plot)
        && (hostile_entry_allowed_on_surface(rules, u, arrives_embarked, (&v.kind, v.embarked))
            || (!u.embarked || !arrives_embarked)
                && crate::air::blocking_surface_unit(rules, &u.kind)
                && game
                    .board
                    .get(v.plot)
                    .is_some_and(|p| !crate::query::is_water(p))
                && crate::air::grounded_at_airfield(rules, game, target, v))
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
    support_attack_allowed_disclosed(
        rules,
        u,
        (&v.kind, v.embarked),
        || crate::bridges::deck(rules, game, v.plot),
        game.units
            .iter()
            .filter(|(_, guard)| guard.owner == v.owner && guard.plot == v.plot)
            .map(|(_, guard)| (guard.kind.as_str(), guard.embarked)),
    )
}

pub(crate) fn support_attack_allowed_disclosed<'a>(
    rules: &Ruleset,
    attacker: &Unit,
    target: (&str, bool),
    deck: impl FnOnce() -> bool,
    mut guards: impl Iterator<Item = (&'a str, bool)>,
) -> bool {
    let (kind, embarked) = target;
    !rules
        .units
        .get(kind)
        .is_some_and(|d| d.class == UnitClass::Support)
        || targets_guarded_support(rules, attacker)
        || !{
            let deck = deck();
            let target_surface = crate::bridges::deck_unit(rules, kind, embarked);
            guards.any(|(kind, embarked)| {
                (!deck || crate::bridges::deck_unit(rules, kind, embarked) == target_surface)
                    && military_kind(rules, kind)
                    && rules
                        .units
                        .get(kind)
                        .is_some_and(|d| d.domain != Domain::Air)
            })
        }
}

#[cfg(test)]
mod stock_capture_formation_tests {
    use super::*;
    use crate::{
        MovementPoints,
        engine::{Command as HostCommand, Simulator},
        setup::{GameConfig, new_game},
        systems::SystemCommand,
    };
    use std::sync::Arc;

    const ACTOR: PlayerId = PlayerId(0);
    const ENEMY: PlayerId = PlayerId(1);

    fn add_unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
        crate::lifecycle::insert_unit(
            game,
            Unit {
                owner,
                kind: kind.into(),
                plot,
                hp: 100,
                charges: u32::from(kind == "builder") * 3,
                movement: MovementPoints::from_whole(2),
                ..Unit::default()
            },
        )
    }

    fn movement_fixture(kind: &str) -> (Simulator, UnitId, UnitId, UnitId, PlotId) {
        let rules = Arc::new(Ruleset::stock());
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let warrior = game
            .units
            .ids_for_owner_in_slot_order(ACTOR)
            .find(|&id| game.units.get(id).unwrap().kind == "warrior")
            .unwrap();
        let vacant_grassland = |id| {
            let plot = game.board.get(id).unwrap();
            plot.terrain == Terrain::Grassland
                && plot.feature.is_none()
                && !plot.hills
                && game.units.ids_at_plot_in_entry_order(id).is_empty()
                && !game.systems.npc.villages.contains(&id)
        };
        let (from, to) = (0..game.board.plots.len() as u32)
            .map(PlotId)
            .filter(|&id| vacant_grassland(id))
            .find_map(|from| {
                game.board
                    .neighbors(from)
                    .into_iter()
                    .find(|&id| vacant_grassland(id))
                    .map(|to| (from, to))
            })
            .unwrap();
        game.units.relocate(warrior, from).unwrap();
        let companion = add_unit(&mut game, ACTOR, kind, from);
        let victim = add_unit(&mut game, ENEMY, "builder", to);
        assert_eq!(
            game.units.stock_owner_unit_id(companion),
            game.units.stock_owner_unit_id(victim)
        );
        assert!(game.units.stock_owner_unit_id(victim).is_some());
        game.diplomacy.relation_mut(ACTOR, ENEMY).at_war = true;
        visibility::refresh_visibility(&rules, &mut game);
        let mut sim = Simulator::new(rules, game).unwrap();
        sim.execute(
            ACTOR,
            HostCommand::System(SystemCommand::Tactics(Command::LinkEscort {
                military: warrior,
                civilian: companion,
            })),
        )
        .unwrap();
        (sim, warrior, companion, victim, to)
    }

    fn assert_formation_entry(
        mut sim: Simulator,
        warrior: UnitId,
        companion: UnitId,
        victim: UnitId,
        to: PlotId,
        captures: bool,
    ) {
        let order = HostCommand::MoveTo {
            unit: companion,
            destination: to,
        };
        assert!(sim.player_view().unwrap().allows(&order).unwrap());
        let report = sim.execute(ACTOR, order).unwrap();
        assert!(!sim.game.units.contains(victim));
        assert_eq!(escort_members(&sim.game, warrior), [warrior, companion]);
        for member in [warrior, companion] {
            assert_eq!(sim.game.units.get(member).unwrap().plot, to);
        }
        assert_eq!(
            report
                .events
                .iter()
                .any(|event| event == "civilian captured"),
            captures
        );
        let captive = sim.game.systems.tactics.civilian_origins.iter().next();
        assert_eq!(captive.is_some(), captures);
        if let Some((&id, &owner)) = captive {
            let unit = sim.game.units.get(id).unwrap();
            assert_eq!(
                (owner, unit.owner, unit.plot, unit.charges),
                (ENEMY, ACTOR, to, 3)
            );
            assert!(unit.movement.is_empty());
            assert!(escort_members(&sim.game, id).is_empty());
        }
    }

    #[test]
    fn stock_move_to_checks_known_owner_unit_ids_after_loading() {
        let (sim, warrior, medic, victim, to) = movement_fixture("medic");
        let saved = sim.snapshot_json().unwrap();
        let tracked = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
        assert_formation_entry(tracked, warrior, medic, victim, to, false);

        let mut legacy: serde_json::Value = serde_json::from_str(&saved).unwrap();
        let units = legacy["game"]["units"].as_object_mut().unwrap();
        units.remove("stock_owner_unit_ids");
        for roster in units["owner_rosters"].as_object_mut().unwrap().values_mut() {
            roster.as_object_mut().unwrap().remove("stock_ids");
        }
        let legacy = Simulator::from_snapshot_json(sim.rules, &legacy.to_string()).unwrap();
        assert_eq!(legacy.game.units.stock_owner_unit_id(victim), None);
        assert_formation_entry(legacy, warrior, medic, victim, to, true);
    }

    #[test]
    fn stock_move_to_allows_a_reused_slot_only_with_compatible_classes() {
        for (kind, captures) in [("medic", true), ("builder", false)] {
            let (mut sim, warrior, companion, victim, to) = movement_fixture(kind);
            crate::lifecycle::remove_unit(&sim.rules, &mut sim.game, victim);
            let victim = add_unit(&mut sim.game, ENEMY, "builder", to);
            let slot = |owner, unit| {
                sim.game
                    .units
                    .ids_for_owner_in_slot_order(owner)
                    .position(|id| id == unit)
                    .unwrap()
            };
            assert_eq!(slot(ACTOR, companion), slot(ENEMY, victim));
            assert_ne!(
                sim.game.units.stock_owner_unit_id(companion),
                sim.game.units.stock_owner_unit_id(victim)
            );
            visibility::refresh_visibility(&sim.rules, &mut sim.game);
            assert_formation_entry(sim, warrior, companion, victim, to, captures);
        }
    }

    #[test]
    fn stock_capture_checks_the_victims_other_formation_members() {
        let (mut sim, warrior, medic, victim, to) = movement_fixture("medic");
        crate::lifecycle::remove_unit(&sim.rules, &mut sim.game, victim);
        let victim = add_unit(&mut sim.game, ENEMY, "builder", to);
        let guard = add_unit(&mut sim.game, ENEMY, "warrior", to);
        for member in [warrior, medic] {
            sim.game.units.relocate(member, to).unwrap();
        }
        assert!(stock_capture_formation_allows(
            &sim.rules, &sim.game, warrior, victim
        ));

        let link = escorts::Link::prepare(
            &sim.rules,
            &sim.game.systems.tactics.units,
            guard,
            victim,
            |id| sim.game.units.get(id),
        )
        .unwrap();
        link.apply(&sim.rules, &mut sim.game);
        assert!(!stock_capture_formation_allows(
            &sim.rules, &sim.game, warrior, victim
        ));
    }
}
