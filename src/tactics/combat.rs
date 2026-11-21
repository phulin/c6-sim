//! Conditional promotion effects and support auras. All queries are pure.
use super::*;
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
    let Some(u) = game.units.get(id) else {
        return 0;
    };
    let enemy = ctx.unit().and_then(|id| game.units.get(id));
    let ed = enemy.and_then(|e| rules.units.get(&e.kind));
    let class = ed.map(|d| d.class);
    let land = ed.is_some_and(|d| d.domain == Domain::Land);
    let sea = ed.is_some_and(|d| d.domain == Domain::Sea);
    let cavalry = matches!(
        class,
        Some(UnitClass::LightCavalry | UnitClass::HeavyCavalry)
    );
    let tile = game.board.get(if ctx.attacking { ctx.to } else { u.plot });
    let district =
        ctx.attacking && ctx.site().is_some() || tile.is_some_and(|p| p.district.is_some());
    let own_tile = game.board.get(u.plot);
    let mut bonus = if rules
        .units
        .get(&u.kind)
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
    for key in &u.promotions {
        bonus += match key.as_str() {
            "battlecry"
                if matches!(
                    class,
                    Some(UnitClass::Melee | UnitClass::Ranged | UnitClass::AntiCavalry)
                ) =>
            {
                7
            }
            "tortoise" if !ctx.attacking && ctx.method.is_ranged() => 10,
            "zweihander" if class == Some(UnitClass::AntiCavalry) => 7,
            "urban_warfare" if district => 10,
            "volley" if ctx.attacking && ctx.method.is_ranged() && land => 5,
            "garrison"
                if own_tile.is_some_and(|p| {
                    p.district.is_some()
                        || p.city.is_some()
                        || p.improvement.as_ref().is_some_and(|i| i.kind == "fort")
                }) =>
            {
                10
            }
            "arrow_storm" if ctx.attacking && ctx.method.is_ranged() && (land || sea) => 7,
            "incendiaries"
                if ctx.attacking && ctx.method.is_ranged() && ctx.city().is_some() => 7,
            "emplacement" if !ctx.attacking && ctx.method == AttackMethod::CityRanged => 10,
            "echelon" if cavalry => 5,
            "thrust" if class == Some(UnitClass::Melee) => 5,
            "schiltron" if !ctx.attacking && class == Some(UnitClass::Melee) => 10,
            "choke_points"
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
            "caparison" if class == Some(UnitClass::AntiCavalry) => 5,
            "coursers"
                if ctx.attacking && matches!(class, Some(UnitClass::Ranged | UnitClass::Siege)) =>
            {
                5
            }
            "spiking_the_guns" if class == Some(UnitClass::Siege) => 7,
            "charge" if ctx.attacking && enemy.is_some_and(|e| e.fortified) => 10,
            "barding" if !ctx.attacking && ctx.method.is_ranged() => 7,
            "marauding" if enemy.is_some() && district => 7,
            "rout" if enemy.is_some_and(|e| e.hp < 100) => 5,
            "armor_piercing" if class == Some(UnitClass::HeavyCavalry) => 7,
            "reactive_armor"
                if !ctx.attacking
                    && matches!(
                        class,
                        Some(UnitClass::HeavyCavalry | UnitClass::AntiCavalry)
                    ) =>
            {
                7
            }
            "grape_shot" if ctx.attacking && land => 7,
            "crew_weapons" if !ctx.attacking => 7,
            "shrapnel" if ctx.attacking && land => 10,
            "shells" if ctx.attacking && ctx.site().is_some() => 10,
            "advanced_rangefinding" if ctx.attacking && sea => 10,
            "ambush" => 20,
            "exploding_palms" => 10,
            "cobra_strike" => 15,
            "jangi_kara"
                if crate::diplomacy::has_suzerain_ability(
                    game,
                    u.owner,
                    crate::diplomacy::SuzerainAbility::Lahore,
                ) =>
            {
                10
            }
            "tegh"
                if !ctx.attacking
                    && enemy.is_some_and(|enemy| {
                        game.units
                            .iter()
                            .filter(|(_, v)| {
                                v.owner == enemy.owner
                                    && game.board.distance(v.plot, u.plot) == Some(1)
                            })
                            .count()
                            >= 2
                    }) =>
            {
                7
            }
            "embolon" | "line_of_battle" if sea => 7,
            "reinforced_hull" if !ctx.attacking && ctx.method.is_ranged() => 10,
            "convoy" if escort(game, id).is_some() || formation(game, id) > 1 => 10,
            "creeping_attack" if class == Some(UnitClass::NavalRaider) => 14,
            "bombardment" if ctx.attacking && ctx.site().is_some() => 7,
            "preparatory_fire" if ctx.attacking && land => 7,
            "rolling_barrage" if ctx.attacking && ctx.site().is_some() => 10,
            "proximity_fuses" if !ctx.attacking && ed.is_some_and(|d| d.domain == Domain::Air) => 7,
            "homing_torpedoes" if sea => 10,
            "dogfighting" if class == Some(UnitClass::AirFighter) => 7,
            "interceptor" if class == Some(UnitClass::AirBomber) => 7,
            "strafe" if ctx.attacking && land && !cavalry => 17,
            "tank_buster" if ctx.attacking && cavalry => 17,
            "box_formation" if !ctx.attacking && class == Some(UnitClass::AirFighter) => 7,
            "torpedo_bomber" if ctx.attacking && sea => 17,
            "close_air_support" if ctx.attacking && land => 12,
            _ => 0,
        };
    }
    // Hold the Line is an aura for adjacent units of a different class.
    if cavalry
        && game.units.iter().any(|(other, v)| {
            other != id
                && v.owner == u.owner
                && v.promotions.contains("hold_the_line")
                && rules
                    .units
                    .get(&v.kind)
                    .zip(rules.units.get(&u.kind))
                    .is_some_and(|(a, b)| a.class != b.class)
                && game.board.distance(u.plot, v.plot) == Some(1)
        })
    {
        bonus += 10;
    }
    let emergency = rules
        .units
        .get(&u.kind)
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
pub fn movement_bonus(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let gdr = i32::from(gdr_upgrade(rules, game, id, "cybernetics")) * 3;
    let convoy = i32::from(
        game.units
            .get(id)
            .and_then(|u| rules.units.get(&u.kind))
            .is_some_and(|d| {
                d.domain == Domain::Land
                    && !matches!(
                        d.class,
                        UnitClass::Civilian | UnitClass::Support | UnitClass::Religious
                    )
            })
            && near_support(game, id, &["supply_convoy"], 1),
    );
    [
        "commando",
        "redeploy",
        "pursuit",
        "helmsman",
        "swift_keel",
        "advanced_engines",
        "dancing_crane",
        "jangi_mojeh",
    ]
    .iter()
    .filter(|k| has(game, id, k))
    .count() as i32
        + gdr
        + convoy
}
pub fn range_bonus(_rules: &Ruleset, game: &Game, id: UnitId) -> u32 {
    u32::from(has(game, id, "forward_observers") || has(game, id, "coincidence_rangefinding"))
        + 2 * u32::from(has(game, id, "drop_tanks") || has(game, id, "long_range"))
}
pub fn sight_bonus(game: &Game, id: UnitId) -> u32 {
    ["spyglass", "rutter", "observation", "scout_planes"]
        .iter()
        .filter(|k| has(game, id, k))
        .count() as u32
}
pub fn ignores_zoc(game: &Game, id: UnitId) -> bool {
    let _ = (game, id);
    false
}
pub fn moves_after_attacking(game: &Game, id: UnitId) -> bool {
    [
        "guerrilla",
        "elite_guard",
        "breakthrough",
        "silent_running",
        "sweeping_wind",
    ]
    .iter()
    .any(|k| has(game, id, k))
}
pub fn attacks_per_turn(game: &Game, id: UnitId) -> u32 {
    1 + u32::from(
        [
            "elite_guard",
            "breakthrough",
            "wolfpack",
            "expert_marksman",
            "sweeping_wind",
        ]
        .iter()
        .any(|k| has(game, id, k)),
    )
}
pub fn can_attack_after_moving(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    let Some(u) = game.units.get(id) else {
        return false;
    };
    let Some(d) = rules.units.get(&u.kind) else {
        return false;
    };
    attack_after_movement(
        d,
        u,
        crate::query::unit_stats(rules, game, id).map(|s| s.movement),
        near_support(game, id, &["supply_convoy"], 1),
    )
}
pub(super) fn attack_after_movement(
    d: &crate::rules::UnitDef,
    u: &Unit,
    allowance: Option<crate::MovementPoints>,
    convoy: bool,
) -> bool {
    d.class != UnitClass::Siege
        || !u.embarked
            && (d.move_and_fire
                || u.has_full_movement(
                    allowance.unwrap_or_else(|| crate::MovementPoints::from_whole(d.movement)),
                )
                || u.promotions.contains("expert_crew")
                || convoy)
}
pub fn can_attack_after_moving_observed(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
    id: UnitId,
) -> bool {
    let Some(u) = o
        .units
        .iter()
        .find(|(i, _)| *i == id)
        .and_then(|(_, v)| v.owned.as_ref())
    else {
        return false;
    };
    let Some(d) = rules.units.get(&u.kind) else {
        return false;
    };
    let convoy = o.units.iter().any(|(_, v)| {
        v.owner == u.owner
            && v.kind == "supply_convoy"
            && crate::action_space::distance(o, u.plot, v.plot).is_some_and(|n| n <= 1)
    });
    attack_after_movement(
        d,
        u,
        o.owned_unit_stats.get(&id).map(|s| s.movement),
        convoy,
    )
}

pub fn flanking_multiplier(game: &Game, id: UnitId) -> i32 {
    if has(game, id, "double_envelopment") || has(game, id, "shadow_strike") {
        2
    } else {
        1
    }
}
pub fn support_multiplier(game: &Game, id: UnitId) -> i32 {
    if has(game, id, "square") { 2 } else { 1 }
}
pub fn amphibious(game: &Game, id: UnitId) -> bool {
    has(game, id, "amphibious")
}
pub fn heals_after_attack(game: &Game, id: UnitId) -> bool {
    has(game, id, "deck_crews") || has(game, id, "tactical_maintenance")
}
pub fn heals_neutral_sea(game: &Game, id: UnitId) -> bool {
    ["auxiliary_ships", "supply_fleet", "supercarrier"]
        .iter()
        .any(|k| has(game, id, k))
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
/// Additive HP per turn; healing eligibility remains the core turn system's responsibility.
pub fn heal_bonus(_rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    if near_support(game, id, &["medic", "supply_convoy"], 1) {
        20
    } else {
        0
    }
}
pub fn siege_range_bonus(game: &Game, id: UnitId) -> u32 {
    u32::from(near_support(game, id, &["observation_balloon", "drone"], 1))
}
pub fn siege_strength_bonus(game: &Game, id: UnitId) -> i32 {
    if near_support(game, id, &["drone"], 1) {
        5
    } else {
        0
    }
}
/// Percentage of normal wall damage. Rams permit ancient-wall melee damage; towers bypass ancient/medieval walls.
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
    let Some(d) = rules.units.get(&u.kind) else {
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
    if !matches!(u.kind.as_str(), "nihang" | "warrior_monk")
        && matches!(d.class, UnitClass::Melee | UnitClass::AntiCavalry)
        && wall <= 1
        && site_support(game, u.owner, facts.plot, &["battering_ram"])
    {
        100
    } else {
        15
    }
}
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
fn site_support(game: &Game, owner: PlayerId, plot: PlotId, kinds: &[&str]) -> bool {
    game.units.iter().any(|(_, u)| {
        u.owner == owner
            && kinds.contains(&u.kind.as_str())
            && game.board.distance(u.plot, plot).is_some_and(|d| d <= 1)
    })
}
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
    let city = facts.city;
    method == AttackMethod::Melee
        && game
            .units
            .get(id)
            .and_then(|u| rules.units.get(&u.kind))
            .is_some_and(|d| matches!(d.class, UnitClass::Melee | UnitClass::AntiCavalry))
        && game
            .units
            .get(id)
            .is_some_and(|u| !matches!(u.kind.as_str(), "nihang" | "warrior_monk"))
        && wall_level(game, city) <= 2
        && game
            .units
            .get(id)
            .is_some_and(|u| site_support(game, u.owner, facts.plot, &["siege_tower"]))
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

/// Public Civ-style damage relation: a uniformly selected base in 24..=36
/// multiplied by exp(0.04 * strength difference). The caller owns RNG order.
pub fn combat_damage(difference: i32, base: u32) -> i32 {
    (f64::from(base) * (0.04 * f64::from(difference)).exp())
        .round()
        .clamp(1.0, f64::from(i32::MAX)) as i32
}
/// Boarding gold is strength-based in this simulator (hundredths gold).
pub fn on_naval_kill(game: &mut Game, id: UnitId, victim_strength: i32) {
    if has(game, id, "boarding") {
        let owner = game.units.get(id).unwrap().owner;
        game.players
            .get_mut(owner)
            .unwrap()
            .add_generated_gold(victim_strength.max(0) * 100);
    }
}

pub fn escort_movement(rules: &Ruleset, game: &Game, id: UnitId, base: i32) -> i32 {
    let Some(other) = escort(game, id) else {
        return base;
    };
    if !has(game, other, "escort_mobility") {
        return base;
    }
    game.units
        .get(other)
        .and_then(|u| rules.units.get(&u.kind))
        .map_or(base, |d| {
            base.max(d.movement + movement_bonus(rules, game, other))
        })
}
pub fn on_kill(rules: &Ruleset, game: &mut Game, id: UnitId, victim: &Unit) {
    if let Some(killer) = game.units.get(id).cloned() {
        on_kill_snapshot(rules, game, &killer, victim);
    }
}
/// Owner-level promotion rewards also apply to simultaneous combat defeats.
pub(crate) fn on_kill_snapshot(rules: &Ruleset, game: &mut Game, killer: &Unit, victim: &Unit) {
    let strength = rules.units.get(&victim.kind).map_or(0, |d| d.melee);
    if rules
        .units
        .get(&victim.kind)
        .is_some_and(|d| d.domain == Domain::Sea)
        && killer.promotions.contains("boarding")
    {
        game.players
            .get_mut(killer.owner)
            .unwrap()
            .add_generated_gold(strength.max(0) * 100);
    }
    if killer.promotions.contains("trehsool_mukh") {
        game.players
            .get_mut(killer.owner)
            .unwrap()
            .add_generated_faith(strength * 50);
    }
}
pub fn ignores_wounded_penalty(game: &Game, id: UnitId) -> bool {
    has(game, id, "sanjo")
}

pub fn gdr_upgrade(rules: &Ruleset, game: &Game, id: UnitId, technology: &str) -> bool {
    game.units.get(id).is_some_and(|u| {
        rules
            .units
            .get(&u.kind)
            .is_some_and(|d| d.class == UnitClass::GiantDeathRobot)
            && game
                .players
                .get(u.owner)
                .is_some_and(|p| p.technologies.contains(technology))
    })
}

pub fn anti_air_defense_bonus(game: &Game, id: UnitId) -> i32 {
    7 * i32::from(has(game, id, "cockpit_armor") || has(game, id, "evasive_maneuvers"))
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
    use crate::ordinary_content::{CombatCondition, PolicyEffect};
    let Some(u) = game.units.get(id) else {
        return 0;
    };
    let Some(def) = rules.units.get(&u.kind) else {
        return 0;
    };
    let enemy = ctx.unit().and_then(|id| game.units.get(id));
    let owner = enemy.map(|u| u.owner).or_else(|| {
        ctx.city()
            .and_then(|id| game.cities.get(id))
            .map(|c| c.owner)
    });
    let battle = ctx.to;
    let friendly = game
        .board
        .get(battle)
        .is_some_and(|p| p.owner == Some(u.owner));
    crate::ordinary_content::active_policy_effects(rules, game, u.owner)
        .map(|e| match e {
            PolicyEffect::ClassCombat(classes, n) if classes.contains(&def.class) => *n,
            PolicyEffect::Combat(condition, n) => {
                let applies = match condition {
                    CombatCondition::All => true,
                    CombatCondition::MeleeAttack => {
                        ctx.attacking
                            && (ctx.method == AttackMethod::Melee
                                || (ctx.method == AttackMethod::Ranged
                                    && def.class == UnitClass::Recon))
                            && u.kind != "warrior_monk"
                    }
                    CombatCondition::Barbarians => owner
                        .and_then(|id| game.players.get(id))
                        .is_some_and(|p| p.kind == PlayerKind::Barbarian),
                    CombatCondition::FriendlyTerritory => friendly,
                    CombatCondition::HomeOrAdjacent => {
                        friendly
                            || game.board.neighbors(battle).iter().any(|id| {
                                game.board
                                    .get(*id)
                                    .is_some_and(|t| t.owner == Some(u.owner))
                            })
                    }
                    CombatCondition::OtherReligion => game
                        .players
                        .get(u.owner)
                        .and_then(|p| p.religion)
                        .zip(
                            owner
                                .and_then(|id| game.players.get(id))
                                .and_then(|p| p.religion),
                        )
                        .is_some_and(|(a, b)| a != b),
                    CombatCondition::EnemyEraAtLeast(era) => enemy
                        .and_then(|u| rules.units.get(&u.kind))
                        .is_some_and(|d| d.era >= *era),
                    CombatCondition::Cities => ctx.city().is_some(),
                    CombatCondition::Units => ctx.unit().is_some(),
                    CombatCondition::ReligiousFriendly => false,
                };
                if applies { *n } else { 0 }
            }
            _ => 0,
        })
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
pub fn fortification_bonus(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let Some(u) = game.units.get(id) else {
        return 0;
    };
    let ordinary = if rules.units.get(&u.kind).is_some_and(|d| d.can_fortify)
        && u.fortified
        && u.activity == crate::model::UnitActivity::Idle
    {
        3 * i32::from(u.fortified_turns.min(2))
    } else {
        0
    };
    ordinary.max(
        if game
            .board
            .get(u.plot)
            .and_then(|p| p.improvement.as_ref())
            .is_some_and(|i| {
                !i.pillaged
                    && rules
                        .improvements
                        .get(&i.kind)
                        .is_some_and(|d| d.automatic_fortification)
            })
        {
            6
        } else {
            0
        },
    )
}

/// Immutable encounter consequence, computed before damage or defeat callbacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Knockback {
    None,
    Retreat(PlotId),
    Blocked(i32),
}

/// Independent profile: surviving land military defenders outside city centers
/// and Encampments retreat to a legal adjacent tile farther from the attacker.
/// Plot ID breaks ties; an entirely blocked retreat adds half the normal damage
/// (rounded up). These numeric/selection rules are not claims of native parity.
pub(crate) fn knockback_plan(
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
        || !rules.units[&a.kind].knockback
        || a.hp <= retaliation
        || d.hp <= damage
        || damage <= retaliation
        || rules.units[&d.kind].domain != Domain::Land
        || !military(rules, d)
        || tile.city.is_some()
        || tile
            .district
            .and_then(|id| game.districts.get(id))
            .is_some_and(|district| {
                crate::civilization::is_kind(
                    rules,
                    crate::civilization::ContentKind::District,
                    &district.kind,
                    "encampment",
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
