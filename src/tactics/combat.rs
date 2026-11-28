//! Conditional promotion effects and support auras. All queries are pure.
use super::*;
use crate::model::DistrictKind;
use PromotionId::*;
/// The method used by the initiating side, shared by both sides of an encounter.
/// Unit promotion class is separate: naval ranged fire is Ranged, not Bombard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttackMethod {
    Melee,
    Ranged,
    Bombard,
    CityRanged,
    AirRanged,
    AirBombard,
    AirInterception,
    AntiAir,
}
impl From<crate::rules::AttackMode> for AttackMethod {
    fn from(mode: crate::rules::AttackMode) -> Self {
        match mode {
            crate::rules::AttackMode::Melee => Self::Melee,
            crate::rules::AttackMode::Ranged => Self::Ranged,
            crate::rules::AttackMode::Bombard => Self::Bombard,
        }
    }
}
impl AttackMethod {
    /// Ranged-defense promotions protect against ordinary unit/city fire and fighter strikes,
    /// not siege/air bombardment, interception, or anti-air fire.
    pub fn is_ranged(self) -> bool {
        matches!(self, Self::Ranged | Self::CityRanged | Self::AirRanged)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct CombatContext {
    pub attacking: bool,
    pub method: AttackMethod,
    /// The other combat entity; a city strike uses its source site here.
    pub opponent: Option<crate::engine::AttackTarget>,
    pub from: PlotId,
    pub to: PlotId,
}
impl CombatContext {
    pub fn unit(&self) -> Option<UnitId> {
        match self.opponent {
            Some(crate::engine::AttackTarget::Unit(id)) => Some(id),
            _ => None,
        }
    }
    pub fn city(&self) -> Option<CityId> {
        match self.opponent {
            Some(crate::engine::AttackTarget::City(id)) => Some(id),
            _ => None,
        }
    }
    pub fn site(&self) -> Option<crate::fortifications::FortifiedSiteId> {
        match self.opponent {
            Some(crate::engine::AttackTarget::City(id)) => {
                Some(crate::fortifications::FortifiedSiteId::City(id))
            }
            Some(crate::engine::AttackTarget::District(id)) => {
                Some(crate::fortifications::FortifiedSiteId::District(id))
            }
            _ => None,
        }
    }
}
pub fn combat_modifier(rules: &Ruleset, game: &Game, id: UnitId, ctx: &CombatContext) -> i32 {
    combat_modifier_at(rules, game, id, ctx, game.units.get(id).map(|u| u.plot))
}

pub(crate) fn combat_modifier_at(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    ctx: &CombatContext,
    defense_plot: Option<PlotId>,
) -> i32 {
    let Some(u) = game.units.get(id) else {
        return 0;
    };
    let enemy = ctx.unit().and_then(|id| game.units.get(id));
    let ed = enemy.and_then(|e| rules.units.get_kind(&e.kind));
    let class = ed.map(|d| d.class);
    let land = ed.is_some_and(|d| d.domain == Domain::Land);
    let sea = ed.is_some_and(|d| d.domain == Domain::Sea);
    let cavalry = matches!(
        class,
        Some(UnitClass::LightCavalry | UnitClass::HeavyCavalry)
    );
    let tile = if ctx.attacking {
        game.board.get(ctx.to)
    } else {
        defense_plot.and_then(|plot| game.board.get(plot))
    };
    let district =
        ctx.attacking && ctx.site().is_some() || tile.is_some_and(|p| p.district.is_some());
    let own_tile = game.board.get(u.plot);
    let mut bonus = if rules
        .units
        .get_kind(&u.kind)
        .is_some_and(|d| d.class == UnitClass::GiantDeathRobot)
    {
        let p = game.players.get(u.owner).unwrap();
        i32::from(
            ctx.attacking
                && ctx.method == AttackMethod::Ranged
                && ctx.city().is_some()
                && p.technologies.contains("advanced_power_cells"),
        ) * 30
            + i32::from(
                !ctx.attacking && (land || sea) && p.technologies.contains("smart_materials"),
            ) * 10
    } else {
        0
    };
    if u.kind == "warrior_monk"
        && let Some(religion) = u.religion
    {
        bonus += crate::congress::religious_combat_modifier(game, religion);
    }
    for promotion in u.promotions.iter_ids() {
        bonus += match promotion {
            Battlecry
                if matches!(
                    class,
                    Some(UnitClass::Melee | UnitClass::Ranged | UnitClass::AntiCavalry)
                ) =>
            {
                7
            }
            Tortoise if !ctx.attacking && ctx.method.is_ranged() => 10,
            Zweihander if class == Some(UnitClass::AntiCavalry) => 7,
            UrbanWarfare if district => 10,
            Volley if ctx.attacking && ctx.method.is_ranged() && land => 5,
            Garrison
                if own_tile.is_some_and(|p| {
                    p.district.is_some()
                        || p.city.is_some()
                        || p.improvement.as_ref().is_some_and(|i| i.kind == "fort")
                }) =>
            {
                10
            }
            ArrowStorm if ctx.attacking && ctx.method.is_ranged() && (land || sea) => 7,
            Incendiaries if ctx.attacking && ctx.method.is_ranged() && ctx.city().is_some() => 7,
            Emplacement if !ctx.attacking && ctx.method == AttackMethod::CityRanged => 10,
            Echelon if cavalry => 5,
            Thrust if class == Some(UnitClass::Melee) => 5,
            Schiltron if !ctx.attacking && class == Some(UnitClass::Melee) => 10,
            ChokePoints
                if !ctx.attacking
                    && own_tile.is_some_and(|p| {
                        p.hills
                            || matches!(
                                p.feature,
                                Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
                            )
                    }) =>
            {
                7
            }
            Caparison if class == Some(UnitClass::AntiCavalry) => 5,
            Coursers
                if ctx.attacking && matches!(class, Some(UnitClass::Ranged | UnitClass::Siege)) =>
            {
                5
            }
            SpikingTheGuns if class == Some(UnitClass::Siege) => 7,
            Charge
                if ctx.attacking
                    && enemy.is_some_and(|enemy| {
                        if rules.id == crate::content::STOCK_RULESET_ID {
                            enemy.fortified_turns > 0
                        } else {
                            enemy.fortified
                        }
                    }) =>
            {
                10
            }
            Barding if !ctx.attacking && ctx.method.is_ranged() => 7,
            Marauding if enemy.is_some() && district => 7,
            Rout if enemy.is_some_and(|e| e.hp < 100) => 5,
            ArmorPiercing if class == Some(UnitClass::HeavyCavalry) => 7,
            ReactiveArmor
                if !ctx.attacking
                    && matches!(
                        class,
                        Some(UnitClass::HeavyCavalry | UnitClass::AntiCavalry)
                    ) =>
            {
                7
            }
            GrapeShot if ctx.attacking && land => 7,
            CrewWeapons if !ctx.attacking => 7,
            Shrapnel if ctx.attacking && land => 10,
            Shells if ctx.attacking && ctx.site().is_some() => 10,
            AdvancedRangefinding if ctx.attacking && sea => 10,
            Ambush => 20,
            ExplodingPalms => 10,
            CobraStrike => 15,
            JangiKara
                if crate::diplomacy::has_suzerain_ability(
                    game,
                    u.owner,
                    crate::diplomacy::SuzerainAbility::Lahore,
                ) =>
            {
                10
            }
            Tegh if !ctx.attacking
                && enemy.is_some_and(|enemy| {
                    game.units
                        .iter()
                        .filter(|(_, v)| {
                            v.owner == enemy.owner && game.board.distance(v.plot, u.plot) == Some(1)
                        })
                        .count()
                        >= 2
                }) =>
            {
                7
            }
            Embolon | LineOfBattle if sea => 7,
            ReinforcedHull if !ctx.attacking && ctx.method.is_ranged() => 10,
            Convoy if is_escorted(game, id) || formation(game, id) > 1 => 10,
            CreepingAttack if class == Some(UnitClass::NavalRaider) => 14,
            Bombardment if ctx.attacking && ctx.site().is_some() => 7,
            PreparatoryFire if ctx.attacking && land => 7,
            RollingBarrage if ctx.attacking && ctx.site().is_some() => 10,
            ProximityFuses if !ctx.attacking && ed.is_some_and(|d| d.domain == Domain::Air) => 7,
            HomingTorpedoes if sea => 10,
            Dogfighting if class == Some(UnitClass::AirFighter) => 7,
            Interceptor if class == Some(UnitClass::AirBomber) => 7,
            Strafe if ctx.attacking && land && !cavalry => 17,
            TankBuster if ctx.attacking && cavalry => 17,
            BoxFormation
                if class == Some(UnitClass::AirFighter)
                    && (!ctx.attacking || rules.id == crate::content::STOCK_RULESET_ID) =>
            {
                7
            }
            TorpedoBomber if ctx.attacking && sea => 17,
            CloseAirSupport if ctx.attacking && land => 12,
            _ => 0,
        };
    }
    // Hold the Line is an aura for adjacent units of a different class.
    if cavalry
        && game.units.iter().any(|(other, v)| {
            other != id
                && v.owner == u.owner
                && v.promotions.contains_id(HoldTheLine)
                && rules
                    .units
                    .get_kind(&v.kind)
                    .zip(rules.units.get_kind(&u.kind))
                    .is_some_and(|(a, b)| a.class != b.class)
                && game.board.distance(u.plot, v.plot) == Some(1)
        })
    {
        bonus += 10;
    }
    let emergency = rules
        .units
        .get_kind(&u.kind)
        .filter(|d| {
            !matches!(
                d.class,
                UnitClass::Civilian | UnitClass::Support | UnitClass::Religious
            )
        })
        // Armed emergency strength effects are unit-versus-unit. City strike
        // rewards have their own consumer in CityRangedAttack.
        .and_then(|_| enemy.map(|u| u.owner))
        .map_or(0, |owner| {
            crate::congress::emergency_combat_bonus(game, u.owner, owner)
        });
    bonus
        + crate::religion::military_strength_bonus(rules, game, u)
        + policy_combat_modifier(rules, game, id, ctx)
        + emergency
        + crate::setup::game_difficulty::modifiers(game, u.owner).combat
}
pub fn combat_bonus(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    opponent: Option<UnitId>,
    attacking: bool,
    method: AttackMethod,
) -> i32 {
    let from = game.units.get(id).map_or(PlotId(0), |u| u.plot);
    let to = opponent
        .and_then(|i| game.units.get(i))
        .map_or(from, |u| u.plot);
    formation_strength(rules, game, id)
        + combat_modifier(
            rules,
            game,
            id,
            &CombatContext {
                opponent: opponent.map(crate::engine::AttackTarget::Unit),
                attacking,
                method,
                from,
                to,
            },
        )
}
pub fn has(game: &Game, id: UnitId, key: &str) -> bool {
    game.units
        .get(id)
        .is_some_and(|u| u.promotions.contains(key))
}
fn has_id(game: &Game, id: UnitId, promotion: PromotionId) -> bool {
    game.units
        .get(id)
        .is_some_and(|u| u.promotions.contains_id(promotion))
}
pub fn movement_bonus(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let Some(unit) = game.units.get(id) else {
        return 0;
    };
    let definition = rules.units.get_kind(&unit.kind);
    intrinsic_movement_bonus(game, unit.owner, definition, Some(&unit.promotions))
}

pub(crate) fn intrinsic_movement_bonus(
    game: &Game,
    owner: PlayerId,
    definition: Option<&UnitDef>,
    promotions: Option<&PromotionSet>,
) -> i32 {
    let gdr = i32::from(gdr_has_technology(game, owner, definition, "cybernetics")) * 3;
    [
        Commando,
        Redeploy,
        Pursuit,
        Helmsman,
        SwiftKeel,
        AdvancedEngines,
        DancingCrane,
        JangiMojeh,
    ]
    .into_iter()
    .filter(|&key| promotions.is_some_and(|set| set.contains_id(key)))
    .count() as i32
        + gdr
}
pub fn range_bonus(_rules: &Ruleset, game: &Game, id: UnitId) -> u32 {
    u32::from(has_id(game, id, ForwardObservers) || has_id(game, id, CoincidenceRangefinding))
        + 2 * u32::from(has_id(game, id, DropTanks) || has_id(game, id, LongRange))
}
pub fn sight_bonus(game: &Game, id: UnitId) -> u32 {
    [Spyglass, Rutter, Observation, ScoutPlanes]
        .into_iter()
        .filter(|k| has_id(game, id, *k))
        .count() as u32
}
pub fn ignores_zoc(game: &Game, id: UnitId) -> bool {
    let _ = (game, id);
    false
}
pub fn moves_after_attacking(game: &Game, id: UnitId) -> bool {
    game.units.get(id).is_some_and(allows_movement_after_attack)
}

fn allows_movement_after_attack(unit: &Unit) -> bool {
    [
        Guerrilla,
        EliteGuard,
        Breakthrough,
        SilentRunning,
        SweepingWind,
    ]
    .into_iter()
    .any(|promotion| unit.promotions.contains_id(promotion))
}

/// Assessed after deducting the attack just made.
pub(crate) fn attack_finishes_movement(game: &Game, id: UnitId) -> bool {
    game.units
        .get(id)
        .is_some_and(|unit| unit.attacks_remaining == 0 && !allows_movement_after_attack(unit))
}

pub(super) fn attack_ready(
    rules: &Ruleset,
    unit: &Unit,
    definition: &crate::rules::UnitDef,
) -> bool {
    if unit.attacks_remaining == 0 {
        return false;
    }
    if rules.id == crate::content::STOCK_RULESET_ID || !unit.movement.is_empty() {
        return true;
    }
    // Authored Wolfpack follow-ups retain their allowance when movement ends.
    !unit.upgrade_finished_moves
        && definition.class == UnitClass::NavalRaider
        && unit.activity == crate::model::UnitActivity::Attacked
        && unit.attacks_remaining == 1
        && unit.promotions.contains_id(Wolfpack)
        && !unit.promotions.contains_id(SilentRunning)
}

pub fn attacks_per_turn(game: &Game, id: UnitId) -> u32 {
    let promotions = game.units.get(id).map(|unit| &unit.promotions);
    attacks_per_turn_with_promotions(game, promotions)
}

pub(crate) fn attacks_per_turn_with_promotions(
    game: &Game,
    promotions: Option<&PromotionSet>,
) -> u32 {
    let mut bonuses = [
        EliteGuard,
        Breakthrough,
        Wolfpack,
        ExpertMarksman,
        SweepingWind,
    ]
    .into_iter()
    .filter(|&key| promotions.is_some_and(|set| set.contains_id(key)));
    let extra = if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        bonuses.count() as u32
    } else {
        u32::from(bonuses.next().is_some())
    };
    1 + extra
}
pub fn can_attack_after_moving(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    let Some(u) = game.units.get(id) else {
        return false;
    };
    let Some(d) = rules.units.get_kind(&u.kind) else {
        return false;
    };
    attack_after_movement(
        rules,
        d,
        u,
        || {
            let stats = if rules.id == crate::content::STOCK_RULESET_ID {
                crate::query::unescorted_unit_stats(rules, game, id)
            } else {
                crate::query::unit_stats(rules, game, id)
            };
            stats.map(|s| s.movement)
        },
        || near_support(game, id, &["supply_convoy"], 1),
    )
}
pub(super) fn attack_after_movement(
    rules: &Ruleset,
    d: &crate::rules::UnitDef,
    u: &Unit,
    allowance: impl FnOnce() -> Option<crate::MovementPoints>,
    convoy: impl FnOnce() -> bool,
) -> bool {
    if d.class != UnitClass::Siege {
        return true;
    }
    let base = crate::MovementPoints::from_whole(d.movement);
    if rules.id == crate::content::STOCK_RULESET_ID {
        let maximum = allowance()
            .unwrap_or(base)
            .with_whole_bonus(i32::from(convoy()));
        return (!u.embarked || d.can_fight_while_embarked)
            && (d.move_and_fire
                || u.promotions.contains_id(ExpertCrew)
                || u.movement >= maximum
                || maximum > base);
    }
    if (u.embarked && !d.can_fight_while_embarked) || u.movement.is_empty() {
        return false;
    }
    if d.move_and_fire
        || u.promotions.contains_id(ExpertCrew)
        || (u.movement_start.is_some() && u.has_full_movement(base))
    {
        return true;
    }
    // A moved Siege unit uses its maximum at the firing position. Older
    // snapshots use that same maximum as their fallback activation allowance.
    let maximum = allowance().unwrap_or(base);
    (u.movement_start.is_none() && u.has_full_movement(maximum))
        || maximum.quarters() >= base.quarters() + crate::MovementPoints::ONE.quarters()
        // Convoy movement is sampled at activation rather than included in UnitStats.
        || convoy()
}

pub fn flanking_multiplier(game: &Game, id: UnitId) -> i32 {
    if has_id(game, id, DoubleEnvelopment) || has_id(game, id, ShadowStrike) {
        2
    } else {
        1
    }
}
pub fn support_multiplier(game: &Game, id: UnitId) -> i32 {
    if has_id(game, id, Square) { 2 } else { 1 }
}
pub fn amphibious(game: &Game, id: UnitId) -> bool {
    has_id(game, id, Amphibious)
}
pub fn heals_after_attack(game: &Game, id: UnitId) -> bool {
    has_id(game, id, DeckCrews)
        || has_id(game, id, GroundCrews)
        || has_id(game, id, TacticalMaintenance)
}

/// Movement and offensive attacks capture the permission available at the time.
pub(crate) fn update_recovery_after_action(game: &mut Game, id: UnitId) {
    let eligible = heals_after_attack(game, id);
    game.units.get_mut(id).unwrap().recovery_eligible = Some(eligible);
}

/// Territorial permission from a naval promotion. Activity rules apply separately.
pub fn heals_outside_friendly_sea(game: &Game, id: UnitId) -> bool {
    sea_healing_promotion_count(game, id) > 0
}

pub(crate) fn sea_healing_promotion_count(game: &Game, id: UnitId) -> i32 {
    i32::from(has_id(game, id, AuxiliaryShips)) + i32::from(has_id(game, id, SupplyFleet))
}
pub fn near_support(game: &Game, id: UnitId, kinds: &[&str], radius: u32) -> bool {
    game.units.get(id).is_some_and(|u| {
        game.units.iter().any(|(_, v)| {
            v.owner == u.owner
                && kinds.contains(&v.kind.as_str())
                && game
                    .board
                    .distance(u.plot, v.plot)
                    .is_some_and(|d| d <= radius)
        })
    })
}
/// Strongest installed healing support for Rest and Repair and authored recovery.
pub fn heal_bonus(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    crate::unit_auras::healing_bonus(rules, game, id)
}
/// Legacy stock proximity query. Effective range comes from [`crate::query::unit_stats`].
pub fn siege_range_bonus(game: &Game, id: UnitId) -> u32 {
    if near_support(
        game,
        id,
        &["observation_balloon", "drone"],
        crate::unit_auras::STOCK_SIEGE_SUPPORT_RADIUS,
    ) {
        crate::unit_auras::STOCK_SIEGE_SUPPORT_RANGE as u32
    } else {
        0
    }
}
/// Legacy stock proximity query. Effective strength comes from [`crate::query::unit_stats`].
pub fn siege_strength_bonus(game: &Game, id: UnitId) -> i32 {
    if near_support(
        game,
        id,
        &["drone"],
        crate::unit_auras::STOCK_SIEGE_SUPPORT_RADIUS,
    ) {
        crate::unit_auras::STOCK_DRONE_SIEGE_STRENGTH
    } else {
        0
    }
}
/// Percentage of normal damage against the outer defenses.
pub fn siege_wall_multiplier(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    city: CityId,
    method: AttackMethod,
) -> i32 {
    site_wall_multiplier(
        rules,
        game,
        id,
        crate::fortifications::FortifiedSiteId::City(city),
        method,
    )
}
pub fn site_wall_multiplier(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    site: crate::fortifications::FortifiedSiteId,
    method: AttackMethod,
) -> i32 {
    let Some(facts) = crate::fortifications::site(rules, game, site) else {
        return 15;
    };
    let city = facts.city;
    let Some(u) = game.units.get(id) else {
        return 15;
    };
    let Some(d) = rules.units.get_kind(&u.kind) else {
        return 15;
    };
    if matches!(site, crate::fortifications::FortifiedSiteId::City(_))
        && method == AttackMethod::Melee
        && crate::civilization::complete::full_city_damage(rules, game, id, city)
    {
        return 100;
    }
    if method == AttackMethod::Ranged && gdr_upgrade(rules, game, id, "advanced_power_cells") {
        return 100;
    }
    if !matches!(u.kind.as_str(), "nihang" | "warrior_monk")
        && crate::diplomacy::citystate_ignores_walls(game, u.owner, d.class)
    {
        return 100;
    }
    if method == AttackMethod::Bombard {
        return 100;
    }
    if method == AttackMethod::Ranged {
        return 50;
    }
    let wall = wall_level(game, city);
    if can_use_siege_support(&u.kind, d.class)
        && wall <= 1
        && site_support(game, u.owner, facts.plot, "battering_ram")
    {
        100
    } else {
        15
    }
}
/// Whether a Siege Tower lets the attack ignore the walls' protection of the garrison.
pub fn bypasses_walls(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    city: CityId,
    method: AttackMethod,
) -> bool {
    bypasses_site_walls(
        rules,
        game,
        id,
        crate::fortifications::FortifiedSiteId::City(city),
        method,
    )
}
fn can_use_siege_support(kind: &str, class: UnitClass) -> bool {
    matches!(class, UnitClass::Melee | UnitClass::AntiCavalry)
        && !matches!(kind, "nihang" | "warrior_monk")
}
fn site_support(game: &Game, owner: PlayerId, plot: PlotId, kind: &str) -> bool {
    game.units.iter().any(|(_, u)| {
        u.owner == owner
            && u.kind == kind
            && game.board.distance(u.plot, plot).is_some_and(|d| d <= 1)
    })
}
/// Siege Tower support allows full garrison damage independently of wall damage.
pub fn bypasses_site_walls(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    site: crate::fortifications::FortifiedSiteId,
    method: AttackMethod,
) -> bool {
    let Some(facts) = crate::fortifications::site(rules, game, site) else {
        return false;
    };
    let Some(u) = game.units.get(id) else {
        return false;
    };
    method == AttackMethod::Melee
        && rules
            .units
            .get_kind(&u.kind)
            .is_some_and(|d| can_use_siege_support(&u.kind, d.class))
        && wall_level(game, facts.city) <= 2
        && site_support(game, u.owner, facts.plot, "siege_tower")
}
pub fn terrain_movement_cost(game: &Game, id: UnitId, to: PlotId, base: i32) -> i32 {
    if game
        .units
        .get(id)
        .zip(game.board.get(to))
        .is_some_and(|(unit, plot)| crate::query::movement::promotion_terrain_discount(unit, plot))
    {
        1
    } else {
        base
    }
}

/// Wall technology survives damage; infer it from buildings rather than current wall hit points.
pub fn wall_level(game: &Game, city: CityId) -> u8 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if game
        .players
        .get(c.owner)
        .is_some_and(|p| p.technologies.contains("steel"))
    {
        return 4;
    }
    c.districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .flat_map(|d| d.buildings.installed())
        .map(|k| match k.as_str() {
            "ancient_walls" => 1,
            "medieval_walls" => 2,
            "renaissance_walls" | "tsikhe" => 3,
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

pub(crate) fn roll_damage_base(rng: &mut crate::rng::Rng) -> u32 {
    24 + rng.below(12).unwrap()
}

pub(crate) fn plot_defense(game: &Game, plot: PlotId) -> i32 {
    game.board.get(plot).map_or(0, |plot| {
        3 * i32::from(plot.hills)
            + match plot.feature {
                Some(Feature::Woods | Feature::Rainforest) => 3,
                Some(feature) if feature.is_fire_affected() => 3,
                Some(Feature::Marsh | Feature::Floodplains) => -2,
                _ => 0,
            }
    })
}

/// Combat Strength in units of 1/256 of a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CombatStrength(i64);

impl CombatStrength {
    const FRACTION_BITS: u32 = 8;
    pub(crate) const SCALE: i64 = 1 << Self::FRACTION_BITS;

    fn whole(points: i64) -> Self {
        Self(points * Self::SCALE)
    }

    pub(crate) fn with_modifiers(self, points: i64) -> Self {
        Self(self.0 + Self::whole(points).0)
    }

    pub(crate) fn with_fixed_modifiers(self, raw_q8: i64) -> Self {
        Self(self.0 + raw_q8)
    }

    pub(crate) fn with_injury(self, damage_percent: i32, reduction_percent: i32) -> Self {
        let percent_fraction =
            |percent| (percent as f32 * 0.01 * Self::SCALE as f32).floor() as i64;
        let fraction = percent_fraction(damage_percent);
        let penalty_rate = 10 * (Self::SCALE - percent_fraction(reduction_percent));
        let penalty = (fraction * penalty_rate) >> Self::FRACTION_BITS;
        Self(self.0 - penalty)
    }

    pub(crate) fn rounded(self) -> i32 {
        ((self.0 + Self::SCALE / 2).div_euclid(Self::SCALE))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }

    pub(crate) fn raw_q8(self) -> i64 {
        self.0
    }
}

impl From<i32> for CombatStrength {
    fn from(points: i32) -> Self {
        Self::whole(i64::from(points))
    }
}

const DAMAGE_EXPONENT_Q8: i64 = 10;

fn rounded_combat_damage(exponent: f32, base: u32) -> i64 {
    (base as f32 * exponent.exp() + 0.5).floor() as i64
}

/// Round the base roll multiplied by exp(10/256 * strength difference).
pub fn combat_damage(difference: i32, base: u32) -> i32 {
    let exponent = difference as f32 * (DAMAGE_EXPONENT_Q8 as f32 / CombatStrength::SCALE as f32);
    CombatDamageRoll::Rounded(rounded_combat_damage(exponent, base)).resolve(i32::MAX, 0)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum CombatDamageRoll {
    Rounded(i64),
    Minimum,
    Maximum,
}

impl CombatDamageRoll {
    pub(crate) fn from_strengths(attack: i32, defense: i32, base: u32) -> Self {
        Self::from_fixed_strengths(attack.into(), defense.into(), base)
    }

    pub(crate) fn from_fixed_strengths(
        attack: CombatStrength,
        defense: CombatStrength,
        base: u32,
    ) -> Self {
        if defense.0 == 0 {
            Self::Maximum
        } else if attack.0 == 0 {
            Self::Minimum
        } else {
            let exponent =
                ((attack.0 - defense.0) * DAMAGE_EXPONENT_Q8) >> CombatStrength::FRACTION_BITS;
            Self::Rounded(rounded_combat_damage(
                exponent as f32 / CombatStrength::SCALE as f32,
                base,
            ))
        }
    }

    pub(crate) fn against_unit(self) -> i32 {
        self.resolve(100, 0)
    }

    /// Wall protection uses a fixed-point fraction of 256.
    pub(crate) fn resolve(self, maximum: i32, wall_protection: u32) -> i32 {
        match self {
            Self::Rounded(amount) => {
                let raw = i128::from(amount);
                let absorbed = raw * i128::from(wall_protection) / 256;
                (raw - absorbed).clamp(1, i128::from(maximum)) as i32
            }
            Self::Minimum => 1,
            Self::Maximum => maximum,
        }
    }
}
/// Converts whole Gold at Standard speed to hundredths at the saved speed.
pub(super) fn scaled_naval_promotion_gold(game: &Game, standard_gold: i32) -> i32 {
    (i64::from(standard_gold.max(0)) * i64::from(crate::environment::speed_percent(game)))
        .min(i64::from(i32::MAX)) as i32
}

/// Boarding uses the naval victim's base melee strength as its Standard Gold reward.
pub fn on_naval_kill(game: &mut Game, id: UnitId, victim_strength: i32) {
    if has_id(game, id, Boarding) {
        let owner = game.units.get(id).unwrap().owner;
        let gold = scaled_naval_promotion_gold(game, victim_strength);
        game.players
            .get_mut(owner)
            .unwrap()
            .add_generated_gold_saturating(gold);
    }
}

pub fn escort_movement(rules: &Ruleset, game: &Game, id: UnitId, base: i32) -> i32 {
    movement_participants(game, id)
        .filter(|&other| other != id && has_id(game, other, EscortMobility))
        .filter_map(|other| {
            let definition = rules.units.get_kind(&game.units.get(other)?.kind)?;
            Some(definition.movement + movement_bonus(rules, game, other))
        })
        .fold(base, i32::max)
}
pub fn on_kill(rules: &Ruleset, game: &mut Game, id: UnitId, victim: &Unit) {
    if let Some(killer) = game.units.get(id).cloned() {
        on_kill_snapshot(rules, game, &killer, victim);
    }
}
/// Owner-level promotion rewards also apply to simultaneous combat defeats.
pub(crate) fn on_kill_snapshot(rules: &Ruleset, game: &mut Game, killer: &Unit, victim: &Unit) {
    let strength = rules.units.get_kind(&victim.kind).map_or(0, |d| d.melee);
    if rules
        .units
        .get_kind(&victim.kind)
        .is_some_and(|d| d.domain == Domain::Sea)
        && killer.promotions.contains_id(Boarding)
    {
        let gold = scaled_naval_promotion_gold(game, strength);
        game.players
            .get_mut(killer.owner)
            .unwrap()
            .add_generated_gold_saturating(gold);
    }
    if killer.promotions.contains_id(TrehsoolMukh) {
        game.players
            .get_mut(killer.owner)
            .unwrap()
            .add_generated_faith(&rules.id, strength * 50);
    }
}
pub fn ignores_wounded_penalty(game: &Game, id: UnitId) -> bool {
    has_id(game, id, Sanjo)
}

pub fn gdr_upgrade(rules: &Ruleset, game: &Game, id: UnitId, technology: &str) -> bool {
    game.units.get(id).is_some_and(|u| {
        gdr_has_technology(game, u.owner, rules.units.get_kind(&u.kind), technology)
    })
}

fn gdr_has_technology(
    game: &Game,
    owner: PlayerId,
    definition: Option<&UnitDef>,
    technology: &str,
) -> bool {
    definition.is_some_and(|d| d.class == UnitClass::GiantDeathRobot)
        && game
            .players
            .get(owner)
            .is_some_and(|p| p.technologies.contains(technology))
}

pub fn anti_air_defense_bonus(game: &Game, id: UnitId) -> i32 {
    7 * i32::from(has_id(game, id, CockpitArmor) || has_id(game, id, EvasiveManeuvers))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StockRawCombatStrengths {
    pub(crate) melee: i32,
    pub(crate) ranged: i32,
    pub(crate) bombard: i32,
}

impl StockRawCombatStrengths {
    pub(crate) fn is_combat(self) -> bool {
        self.melee > 0 || self.ranged > 0 || self.bombard > 0
    }
}

/// Live stock strengths before encounter modifiers such as wounds and terrain.
pub(crate) fn stock_raw_combat_strengths(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    unit: &Unit,
    definition: &UnitDef,
) -> StockRawCombatStrengths {
    stock_raw_combat_strengths_with_melee(
        rules,
        game,
        unit.owner,
        formation(game, id),
        definition,
        query::unit_base_melee_defense(game, unit, definition),
    )
}

pub(super) fn stock_raw_combat_strengths_with_melee(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    size: u8,
    definition: &UnitDef,
    melee: i32,
) -> StockRawCombatStrengths {
    // Religious definitions share the melee field with theological strength.
    let melee = if definition.class == UnitClass::Religious {
        0
    } else {
        melee
    };
    let formation_bonus = cities::formation_strength(size);
    let owner_bonus = if formation_bonus > 0 && definition.domain != Domain::Sea {
        game.players.get(owner).map_or(0, |owner| {
            crate::civilization::complete::formation_strength_bonus(rules, owner, size)
        })
    } else {
        0
    };
    let with_formation = |base: i32, bonus| {
        if base > 0 {
            base.saturating_add(bonus)
        } else {
            base
        }
    };
    StockRawCombatStrengths {
        melee: with_formation(melee, formation_bonus + owner_bonus),
        ranged: with_formation(definition.ranged, formation_bonus + owner_bonus),
        bombard: with_formation(definition.bombard, formation_bonus),
    }
}

/// Static strength belongs to unit statistics; conditional combat modifiers omit it.
pub fn formation_strength(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let base = match formation(game, id) {
        2 => 10,
        3 => 17,
        _ => 0,
    };
    let bonus = game
        .units
        .get(id)
        .and_then(|u| game.players.get(u.owner))
        .map_or(0, |p| {
            crate::civilization::complete::formation_strength_bonus(rules, p, formation(game, id))
        });
    base + bonus
}

pub fn policy_combat_modifier(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    ctx: &CombatContext,
) -> i32 {
    crate::modifier::combat_policy_modifiers(rules, game, id, ctx)
        .map(|modifier| modifier.strength)
        .sum()
}
pub fn fort_defense_bonus(game: &Game, plot: PlotId) -> i32 {
    4 * i32::from(
        game.board
            .get(plot)
            .and_then(|p| p.improvement.as_ref())
            .is_some_and(|i| {
                !i.pillaged
                    && matches!(i.kind.as_str(), "fort" | "roman_fort" | "pa" | "great_wall")
            }),
    )
}

pub(crate) fn stock_entry_fortification_turns(rules: &Ruleset, game: &Game, plot: PlotId) -> u8 {
    let Some(tile) = game.board.get(plot) else {
        return 0;
    };
    // An installed improvement owns the entry check even when pillaged.
    if let Some(improvement) = &tile.improvement {
        return improvement_fortification_turns(rules, improvement);
    }
    let Some(wonder) = tile.wonder.as_ref().filter(|kind| {
        game.world
            .wonders
            .get(*kind)
            .and_then(|&city| game.cities.get(city))
            .is_some_and(|city| city.territory.contains(&plot))
    }) else {
        return 0;
    };
    rules.wonders.get(wonder.as_str()).map_or(0, |definition| {
        definition
            .effects
            .iter()
            .find_map(|effect| match effect {
                crate::ordinary_content::WonderEffect::GrantFortification(turns) if *turns > 0 => {
                    Some(*turns)
                }
                _ => None,
            })
            .unwrap_or(0)
    })
}

pub(crate) fn improvement_fortification_turns(rules: &Ruleset, improvement: &Improvement) -> u8 {
    2 * u8::from(
        !improvement.pillaged
            && rules
                .improvements
                .get(improvement.kind.as_str())
                .is_some_and(|definition| definition.automatic_fortification),
    )
}

pub(crate) fn grant_built_improvement_fortification(
    rules: &Ruleset,
    game: &mut Game,
    plot: PlotId,
) {
    if rules.id != crate::content::STOCK_RULESET_ID {
        return;
    }
    let turns = game
        .board
        .get(plot)
        .and_then(|tile| tile.improvement.as_ref())
        .map_or(0, |improvement| {
            improvement_fortification_turns(rules, improvement)
        });
    if turns > 0 {
        for (_, unit) in game.units.iter_mut().filter(|(_, unit)| unit.plot == plot) {
            unit.fortified_turns = turns;
        }
    }
}

pub fn fortification_bonus(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let Some(u) = game.units.get(id) else {
        return 0;
    };
    if rules.id == crate::content::STOCK_RULESET_ID {
        return 3 * i32::from(u.fortified_turns);
    }
    let ordinary = if rules.units.get_kind(&u.kind).is_some_and(|d| d.can_fortify)
        && u.fortified
        && u.activity == crate::model::UnitActivity::Idle
    {
        3 * i32::from(u.fortified_turns.min(2))
    } else {
        0
    };
    let improvement_bonus = game
        .board
        .get(u.plot)
        .and_then(|tile| tile.improvement.as_ref())
        .map_or(0, |improvement| {
            3 * i32::from(improvement_fortification_turns(rules, improvement))
        });
    ordinary.max(improvement_bonus)
}

/// Immutable encounter consequence, computed before damage or defeat callbacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Knockback {
    None,
    Retreat(PlotId),
    Blocked(i32),
}

/// In authored rules, surviving land military defenders outside city centers
/// and Encampments retreat to a legal adjacent tile farther from the attacker.
/// Plot ID breaks ties; an entirely blocked retreat adds half the normal damage
/// (rounded up).
pub(crate) fn authored_knockback_plan(
    rules: &Ruleset,
    game: &Game,
    attacker: UnitId,
    defender: UnitId,
    method: AttackMethod,
    damage: i32,
    retaliation: i32,
) -> Knockback {
    let Some(a) = game.units.get(attacker) else {
        return Knockback::None;
    };
    let Some(d) = game.units.get(defender) else {
        return Knockback::None;
    };
    let tile = game.board.get(d.plot).expect("validated defender plot");
    if method != AttackMethod::Melee
        || !rules
            .units
            .get_kind(&a.kind)
            .expect("no entry found for key")
            .knockback
        || a.hp <= retaliation
        || d.hp <= damage
        || damage <= retaliation
        || rules
            .units
            .get_kind(&d.kind)
            .expect("no entry found for key")
            .domain
            != Domain::Land
        || !military(rules, d)
        || tile.city.is_some()
        || tile
            .district
            .and_then(|id| game.districts.get(id))
            .is_some_and(|district| {
                crate::civilization::is_kind(
                    rules,
                    crate::civilization::ContentKind::District,
                    district.kind.as_str(),
                    DistrictKind::Encampment.as_str(),
                )
            })
    {
        return Knockback::None;
    }
    let destination = game
        .board
        .neighbors(d.plot)
        .into_iter()
        .filter(|to| {
            game.board
                .distance(a.plot, *to)
                .is_some_and(|distance| distance > 1)
        })
        .filter(|to| crate::query::can_enter(rules, game, defender, *to))
        // Forced retreat cannot capture or destroy another participant on entry.
        .filter(|to| {
            !game
                .units
                .iter()
                .any(|(_, u)| u.plot == *to && u.owner != d.owner)
        })
        .min();
    destination.map_or(Knockback::Blocked((damage + 1) / 2), Knockback::Retreat)
}

/// The stock retreat tries the opposite direction first, then its clockwise and
/// counterclockwise flanks. Without an opposite neighbor it skips the attempt.
pub(crate) fn stock_retreat_candidates(
    game: &Game,
    attacker: Option<PlotId>,
    defender: PlotId,
) -> Option<[Option<PlotId>; 3]> {
    let board = game.board.geometry();
    let origin = board.hex(defender)?;
    let away = if let Some(attacker) = attacker {
        (0..6).find(|&direction| board.id_at(origin.neighbor(direction + 3)) == Some(attacker))?
    } else {
        // On the stock maps, the southwest direction points to the removed
        // attacker's off-map coordinates, so the retreat starts northeast.
        5
    };
    let direct = board.id_at(origin.neighbor(away))?;
    Some([
        Some(direct),
        board.id_at(origin.neighbor(away + 1)),
        board.id_at(origin.neighbor(away + 5)),
    ])
}
