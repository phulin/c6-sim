//! Combat profiles and recovery for City Centers and defensible districts.
use crate::model::DistrictKind;
use crate::{
    content::STOCK_RULESET_ID,
    ids::*,
    model::{Feature, Game, PlayerKind, Production, Terrain, Unit},
    query,
    rules::{Domain, Ruleset, UnitClass},
    tactics::{AttackMethod, CombatDamageRoll},
};
use serde::{Deserialize, Serialize};

const CITY_INNER_MAX: i32 = 200;
const DISTRICT_INNER_MAX: i32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FortifiedSiteId {
    City(CityId),
    District(DistrictId),
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OuterDefense {
    pub damage: u32,
    /// Last positive damage change to either Garrison health or Outer Defenses.
    #[serde(alias = "last_attack_round")]
    pub last_damage_turn: Option<u32>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DistrictFortification {
    pub inner_hp: i32,
    pub outer: OuterDefense,
    pub shots_used: u32,
}
impl Default for DistrictFortification {
    fn default() -> Self {
        Self {
            inner_hp: DISTRICT_INNER_MAX,
            outer: OuterDefense::default(),
            shots_used: 0,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryProcess {
    OuterDefenses,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FortifiedSite {
    pub id: FortifiedSiteId,
    pub city: CityId,
    pub owner: PlayerId,
    pub plot: PlotId,
    pub inner_hp: i32,
    pub inner_max: i32,
    pub capacity: u32,
    pub remaining: u32,
    pub damage: u32,
    #[serde(alias = "last_attack_round")]
    pub last_damage_turn: Option<u32>,
    pub completed: bool,
    pub shots_used: u32,
}
pub fn wall_family(rules: &Ruleset, key: &str) -> bool {
    const WALLS: [&str; 3] = ["ancient_walls", "medieval_walls", "renaissance_walls"];
    if !rules.unique_content.contains_key(key) {
        return WALLS.contains(&key) && rules.buildings.contains_key(key);
    }
    WALLS.iter().any(|base| {
        crate::civilization::is_kind(rules, crate::civilization::ContentKind::Building, key, base)
    })
}
pub fn steel(game: &Game, owner: PlayerId) -> bool {
    game.players
        .get(owner)
        .is_some_and(|p| p.technologies.contains("steel"))
}
pub fn capacity(rules: &Ruleset, game: &Game, city: CityId) -> u32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if steel(game, c.owner) {
        return 400;
    }
    c.districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .flat_map(|d| d.buildings.installed())
        .filter(|key| wall_family(rules, key))
        .filter_map(|key| rules.buildings.get(key))
        .map(|b| b.defense.max(0) as u32)
        .fold(0u32, u32::saturating_add)
}
pub fn city_remaining(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    game.cities.get(city).map_or(0, |c| {
        capacity(rules, game, city)
            .saturating_sub(c.outer_defense.damage)
            .min(i32::MAX as u32) as i32
    })
}
pub fn site(rules: &Ruleset, game: &Game, id: FortifiedSiteId) -> Option<FortifiedSite> {
    let (city, plot, inner_hp, inner_max, outer, completed, shots_used) = match id {
        FortifiedSiteId::City(id) => {
            let c = game.cities.get(id)?;
            (
                id,
                c.plot,
                c.hp,
                CITY_INNER_MAX,
                &c.outer_defense,
                true,
                game.systems
                    .tactics
                    .city_attack_counts
                    .get(&id)
                    .copied()
                    .unwrap_or(u32::from(game.systems.tactics.city_attacks.contains(&id))),
            )
        }
        FortifiedSiteId::District(id) => {
            let d = game.districts.get(id)?;
            let f = d.fortification.as_ref()?;
            (
                d.city,
                d.plot,
                f.inner_hp,
                DISTRICT_INNER_MAX,
                &f.outer,
                crate::production::district_completed(d),
                f.shots_used,
            )
        }
    };
    let owner = game.cities.get(city)?.owner;
    let capacity = if completed {
        capacity(rules, game, city)
    } else {
        0
    };
    Some(FortifiedSite {
        id,
        city,
        owner,
        plot,
        inner_hp,
        inner_max,
        capacity,
        remaining: capacity.saturating_sub(outer.damage),
        damage: outer.damage,
        last_damage_turn: outer.last_damage_turn,
        completed,
        shots_used,
    })
}
pub fn sites(game: &Game, city: CityId) -> Vec<FortifiedSiteId> {
    let mut result = vec![FortifiedSiteId::City(city)];
    let mut districts: Vec<_> = game
        .cities
        .get(city)
        .into_iter()
        .flat_map(|c| c.districts.iter())
        .copied()
        .filter(|id| {
            game.districts
                .get(*id)
                .is_some_and(|d| d.fortification.is_some())
        })
        .collect();
    districts.sort();
    result.extend(districts.into_iter().map(FortifiedSiteId::District));
    result
}
pub fn outer_mut(game: &mut Game, id: FortifiedSiteId) -> Option<&mut OuterDefense> {
    match id {
        FortifiedSiteId::City(id) => Some(&mut game.cities.get_mut(id)?.outer_defense),
        FortifiedSiteId::District(id) => {
            Some(&mut game.districts.get_mut(id)?.fortification.as_mut()?.outer)
        }
    }
}
fn record_damage(game: &mut Game, id: FortifiedSiteId) {
    let turn = game.turn;
    if let Some(f) = outer_mut(game, id) {
        f.last_damage_turn = Some(turn);
    }
}
pub fn set_inner(game: &mut Game, id: FortifiedSiteId, hp: i32) {
    match id {
        FortifiedSiteId::City(id) => game.cities.get_mut(id).unwrap().hp = hp,
        FortifiedSiteId::District(id) => {
            game.districts
                .get_mut(id)
                .unwrap()
                .fortification
                .as_mut()
                .unwrap()
                .inner_hp = hp
        }
    }
}
/// One layered damage kernel. Caller owns RNG and city-only capture/trait effects.
#[derive(Clone, Copy, Debug)]
pub struct Damage<Amount = i32> {
    pub inner_amount: Amount,
    pub wall_amount: Amount,
    pub wall_percent: i32,
    pub bypass: bool,
    pub full_inner: bool,
    pub melee: bool,
}
pub fn damage(rules: &Ruleset, game: &mut Game, id: FortifiedSiteId, hit: Damage) -> bool {
    let rolled_amount =
        |amount| (amount > 0).then_some(CombatDamageRoll::Rounded(i64::from(amount)));
    damage_rolled(
        rules,
        game,
        id,
        None,
        Damage {
            inner_amount: rolled_amount(hit.inner_amount),
            wall_amount: rolled_amount(hit.wall_amount),
            wall_percent: hit.wall_percent,
            bypass: hit.bypass,
            full_inner: hit.full_inner,
            melee: hit.melee,
        },
    )
    .reduced_to_zero
}

pub(crate) struct RolledDamageResult {
    pub(crate) inner_damage: i32,
    pub(crate) reduced_to_zero: bool,
}

pub(crate) fn damage_rolled(
    rules: &Ruleset,
    game: &mut Game,
    id: FortifiedSiteId,
    attacker: Option<(PlayerId, AttackMethod)>,
    hit: Damage<Option<CombatDamageRoll>>,
) -> RolledDamageResult {
    let site = site(rules, game, id).expect("validated site");
    plan_rolled_damage(rules, game, site, attacker, hit).apply(game)
}

pub(crate) struct RolledDamagePlan {
    pub(crate) site: FortifiedSite,
    inner_damage: i32,
    outer_damage: u32,
    minimum_inner_hp: i32,
}

impl RolledDamagePlan {
    pub(crate) fn resolve_mutual_lethality(&mut self, attacker_hp: i32, retaliation: &mut i32) {
        if self.inner_damage >= self.site.inner_hp && *retaliation >= attacker_hp {
            if *retaliation - attacker_hp > self.inner_damage - self.site.inner_hp {
                // The signed delta restores an already exhausted Garrison to 1 HP.
                self.inner_damage = self.site.inner_hp - 1;
            } else {
                *retaliation = attacker_hp - 1;
            }
        }
    }

    /// Signed Garrison damage before applying the City's HP floor.
    pub(crate) fn raw_inner_damage(&self) -> i32 {
        self.inner_damage
    }

    pub(crate) fn apply(self, game: &mut Game) -> RolledDamageResult {
        let inner_damage = self.raw_inner_damage();
        RolledDamageResult {
            inner_damage,
            reduced_to_zero: apply_site_damage(
                game,
                &self.site,
                self.outer_damage,
                inner_damage,
                self.minimum_inner_hp,
            ),
        }
    }
}

pub(crate) fn plan_rolled_damage(
    rules: &Ruleset,
    game: &Game,
    s: FortifiedSite,
    attacker: Option<(PlayerId, AttackMethod)>,
    hit: Damage<Option<CombatDamageRoll>>,
) -> RolledDamagePlan {
    let Damage {
        inner_amount,
        wall_amount,
        wall_percent,
        bypass,
        full_inner,
        melee,
    } = hit;
    let has_wall_layer = s.remaining > 0 && !bypass;
    let wall_protection = if has_wall_layer && !full_inner {
        (256 * u64::from(s.remaining) / u64::from(s.capacity)) as u32
    } else {
        0
    };
    let inner = inner_amount.map_or(0, |amount| amount.resolve(s.inner_max, wall_protection));
    let outer = if has_wall_layer && let Some(amount) = wall_amount {
        let capped = amount.resolve(s.inner_max, 0);
        (i64::from(capped) * i64::from(wall_percent) / 100).clamp(0, i64::from(u32::MAX)) as u32
    } else {
        0
    };
    // City Center combat can exhaust the Garrison without taking the city.
    let attacker = attacker.and_then(|(owner, method)| {
        game.players
            .get(owner)
            .map(|player| (owner, player.kind, method))
    });
    let minimum_inner_hp = match (s.id, attacker) {
        (FortifiedSiteId::City(city), Some((owner, kind, _))) => i32::from(
            kind != PlayerKind::Major
                && crate::lifecycle::city_protected_from_nonmajor(game, city, owner),
        ),
        (
            FortifiedSiteId::District(_),
            Some((_, _, AttackMethod::Ranged | AttackMethod::Bombard)),
        ) if rules.id == STOCK_RULESET_ID => 0,
        _ => i32::from(!melee),
    };
    RolledDamagePlan {
        site: s,
        inner_damage: inner,
        outer_damage: outer,
        minimum_inner_hp,
    }
}
pub fn apply_layers(
    rules: &Ruleset,
    game: &mut Game,
    id: FortifiedSiteId,
    outer_damage: u32,
    inner: i32,
    melee: bool,
) -> bool {
    let s = site(rules, game, id).expect("validated site");
    apply_site_damage(game, &s, outer_damage, inner, i32::from(!melee))
}

pub(crate) fn apply_site_damage(
    game: &mut Game,
    s: &FortifiedSite,
    outer_damage: u32,
    inner: i32,
    minimum_inner_hp: i32,
) -> bool {
    if outer_damage > 0 || inner > 0 {
        record_damage(game, s.id);
    }
    let outer_damage = outer_damage.min(s.remaining);
    if outer_damage > 0 {
        outer_mut(game, s.id).unwrap().damage = s.damage + outer_damage;
    }
    let hp = s.inner_hp.saturating_sub(inner).max(minimum_inner_hp);
    set_inner(game, s.id, hp);
    hp == 0
}
pub fn initialize_district(rules: &Ruleset, game: &mut Game, id: DistrictId) {
    let Some(d) = game.districts.get(id) else {
        return;
    };
    let defensible = rules.districts.get(d.kind).is_some_and(|d| d.defensible);
    let complete = crate::production::district_completed(d);
    let injury = game
        .cities
        .get(d.city)
        .map_or(0, |c| c.outer_defense.damage);
    let d = game.districts.get_mut(id).unwrap();
    if !defensible {
        d.fortification = None;
    } else if d.fortification.is_none() {
        let mut f = DistrictFortification::default();
        if complete {
            f.outer.damage = injury;
        }
        d.fortification = Some(f);
    }
}
pub fn completed_district(rules: &Ruleset, game: &mut Game, id: DistrictId) {
    initialize_district(rules, game, id);
    let injury = game
        .districts
        .get(id)
        .and_then(|d| game.cities.get(d.city))
        .map_or(0, |c| c.outer_defense.damage);
    if let Some(f) = game
        .districts
        .get_mut(id)
        .and_then(|d| d.fortification.as_mut())
    {
        f.outer.damage = injury;
    }
}
pub fn blocks_entry(game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .and_then(|t| t.district)
        .and_then(|id| game.districts.get(id))
        .is_some_and(|d| {
            d.fortification.as_ref().is_some_and(|f| f.inner_hp > 0)
                && game.cities.get(d.city).is_some_and(|c| c.owner != actor)
        })
}
pub fn protects(game: &Game, owner: PlayerId, plot: PlotId) -> bool {
    game.board.get(plot).is_some_and(|t| {
        t.city
            .and_then(|id| game.cities.get(id))
            .is_some_and(|c| c.owner == owner && c.hp > 0)
            || t.district
                .and_then(|id| game.districts.get(id))
                .is_some_and(|d| {
                    d.fortification.as_ref().is_some_and(|f| f.inner_hp > 0)
                        && game.cities.get(d.city).is_some_and(|c| c.owner == owner)
                })
    })
}
/// Authoritative siege status for a City Center or defensible district.
pub fn under_siege(rules: &Ruleset, game: &Game, id: FortifiedSiteId) -> bool {
    site(rules, game, id)
        .is_some_and(|site| site_under_siege(rules, game, id, site.city, site.owner, site.plot))
}

fn site_under_siege(
    rules: &Ruleset,
    game: &Game,
    id: FortifiedSiteId,
    city: CityId,
    owner: PlayerId,
    site_plot: PlotId,
) -> bool {
    let stock = rules.id == STOCK_RULESET_ID;
    if (stock || matches!(id, FortifiedSiteId::City(_)))
        && crate::diplomacy::prevents_siege(game, city)
    {
        return false;
    }
    if stock {
        return stock_site_under_siege(rules, game, owner, site_plot);
    }

    let contributes = |id: UnitId, unit: &Unit| {
        unit.hp > 0
            && rules.units.get_kind(&unit.kind).is_some_and(|def| {
                matches!(def.domain, Domain::Land | Domain::Sea)
                    && def.melee > 0
                    && query::stacking_layer(def.class) == 0
            })
            && (!crate::tactics::concealed(rules, game, id)
                || crate::visibility::unit_visible(rules, game, owner, id))
    };
    let mut under_pressure = false;
    let mut neighbors = [PlotId(0); 6];
    let adjacent = game.board.neighbors_into(site_plot, &mut neighbors);
    let closed = adjacent.iter().copied().all(|plot| {
        let tile = game.board.get(plot).expect("board neighbor");
        if tile.terrain == Terrain::Mountain || !crate::geography::passable(game, plot) {
            return true;
        }
        let occupied = game.units.iter().any(|(id, unit)| {
            unit.plot == plot && query::at_war(game, owner, unit.owner) && contributes(id, unit)
        });
        let domain = if query::is_water(tile) {
            Domain::Sea
        } else {
            Domain::Land
        };
        let blocked = occupied
            || query::zone_of_control_with(rules, game, owner, plot, domain, |id| {
                game.units.get(id).is_some_and(|unit| contributes(id, unit))
            });
        under_pressure |= blocked;
        blocked
    });
    closed && under_pressure
}

fn stock_site_under_siege(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    site_plot: PlotId,
) -> bool {
    let occupied = |plot| {
        game.units.iter().any(|(id, unit)| {
            unit.plot == plot
                && unit.hp > 0
                && query::at_war(game, owner, unit.owner)
                && rules.units.get_kind(&unit.kind).is_some_and(|def| {
                    def.domain != Domain::Air
                        && (def.melee > 0 || def.ranged > 0 || def.bombard > 0)
                })
                && crate::visibility::unit_visible(rules, game, owner, id)
        })
    };
    if occupied(site_plot) {
        return true;
    }

    let mut neighbors = [PlotId(0); 6];
    game.board
        .neighbors_into(site_plot, &mut neighbors)
        .iter()
        .copied()
        .all(|plot| {
            let Some(tile) = game.board.get(plot) else {
                return true;
            };
            if tile.terrain == Terrain::Mountain
                || tile.feature == Some(Feature::Ice)
                || !crate::geography::passable(game, plot)
            {
                return true;
            }
            let domain = if query::is_water(tile) {
                Domain::Sea
            } else {
                Domain::Land
            };
            occupied(plot)
                || query::movement::stock_siege_zone_of_control(rules, game, owner, plot, domain)
        })
}

pub fn recover_inner(rules: &Ruleset, game: &mut Game, id: FortifiedSiteId) {
    let stock = rules.id == STOCK_RULESET_ID;
    let (city, owner, plot, inner_hp, inner_max, pillaged) = match id {
        FortifiedSiteId::City(id) => {
            let Some(city) = game.cities.get(id) else {
                return;
            };
            (
                id,
                city.owner,
                city.plot,
                city.hp,
                CITY_INNER_MAX,
                city_center_pillaged(game, city.plot),
            )
        }
        FortifiedSiteId::District(id) => {
            let Some(district) = game.districts.get(id) else {
                return;
            };
            let (Some(fortification), Some(city)) =
                (&district.fortification, game.cities.get(district.city))
            else {
                return;
            };
            (
                district.city,
                city.owner,
                district.plot,
                fortification.inner_hp,
                DISTRICT_INNER_MAX,
                district.pillaged,
            )
        }
    };
    if inner_hp >= inner_max {
        return;
    }
    if stock || matches!(id, FortifiedSiteId::City(_)) {
        if pillaged || crate::air::fallout_at(game, plot) {
            return;
        }
    } else if game
        .units
        .iter()
        .any(|(_, unit)| unit.plot == plot && query::at_war(game, owner, unit.owner))
    {
        return;
    }
    if !site_under_siege(rules, game, id, city, owner, plot) {
        set_inner(game, id, (inner_hp + 20).min(inner_max));
    }
}

fn city_center_pillaged(game: &Game, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .and_then(|tile| tile.district)
        .and_then(|id| game.districts.get(id))
        .is_some_and(|district| district.pillaged)
}

pub(crate) fn stock_garrison_recovery_sites(game: &Game, owner: PlayerId) -> Vec<FortifiedSiteId> {
    let mut sites = Vec::new();
    for &id in &game.players.get(owner).unwrap().cities {
        let Some(city) = game.cities.get(id).filter(|city| city.owner == owner) else {
            continue;
        };
        if city.hp < CITY_INNER_MAX
            && !city_center_pillaged(game, city.plot)
            && !crate::air::fallout_at(game, city.plot)
        {
            sites.push(FortifiedSiteId::City(id));
        }
        for &district in &city.districts {
            if game.districts.get(district).is_some_and(|district| {
                district.city == id
                    && district
                        .fortification
                        .as_ref()
                        .is_some_and(|f| f.inner_hp < DISTRICT_INNER_MAX)
                    && !district.pillaged
                    && !crate::air::fallout_at(game, district.plot)
            }) {
                sites.push(FortifiedSiteId::District(district));
            }
        }
    }
    sites
}

pub(crate) fn recover_districts(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    let Some(player) = game.players.get(owner) else {
        return;
    };
    let mut districts = Vec::new();
    for &city_id in &player.cities {
        let Some(city) = game.cities.get(city_id).filter(|city| city.owner == owner) else {
            continue;
        };
        districts.extend(city.districts.iter().copied().filter(|&id| {
            game.districts
                .get(id)
                .filter(|district| district.city == city_id)
                .and_then(|district| district.fortification.as_ref())
                .is_some_and(|fortification| fortification.inner_hp < DISTRICT_INNER_MAX)
        }));
    }
    // Preserve district store order when city rosters have changed hands.
    districts.sort_unstable();
    districts.dedup();
    for id in districts {
        recover_inner(rules, game, FortifiedSiteId::District(id));
    }
}
pub fn recovery(rules: &Ruleset, item: &Production) -> bool {
    matches!(item, Production::Project(k) if rules.projects.get(k.as_str()).is_some_and(|p| p.recovery == Some(RecoveryProcess::OuterDefenses)))
}
fn completed_sites(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> impl Iterator<Item = FortifiedSite> {
    sites(game, city)
        .into_iter()
        .filter_map(|id| site(rules, game, id))
        .filter(|site| site.completed)
}

/// Highest raw Outer Defenses damage among the city’s completed sites.
pub fn missing(rules: &Ruleset, game: &Game, city: CityId) -> u32 {
    completed_sites(rules, game, city)
        .map(|site| site.damage)
        .max()
        .unwrap_or(0)
}

pub fn newest_damage_turn(rules: &Ruleset, game: &Game, city: CityId) -> Option<u32> {
    completed_sites(rules, game, city)
        .filter_map(|site| site.last_damage_turn)
        .max()
}

pub fn recovery_gate(rules: &Ruleset, game: &Game, city: CityId) -> Result<(), String> {
    if capacity(rules, game, city) == 0 || missing(rules, game, city) == 0 {
        return Err("no damaged outer defenses".into());
    }
    if newest_damage_turn(rules, game, city).is_some_and(|turn| game.turn.saturating_sub(turn) < 3)
    {
        return Err(
            "Repair Outer Defenses requires three turns without Garrison or Outer Defenses damage"
                .into(),
        );
    }
    Ok(())
}

fn repair_cost_at_speed(rules: &Ruleset, game: &Game, city: CityId, speed: u32) -> i32 {
    let whole = i64::from(missing(rules, game, city) / 10) * i64::from(speed) / 100;
    whole.min(i64::from(i32::MAX / 100)) as i32 * 100
}

pub(crate) fn unscaled_repair_cost(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    repair_cost_at_speed(rules, game, city, 100)
}

pub fn remaining_work(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    repair_cost_at_speed(rules, game, city, crate::environment::speed_percent(game))
}

pub(crate) fn modified_repair_work(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    base: i32,
    percent: i64,
) -> i128 {
    modified_repair_work_exact(rules, game, city, base.into(), percent)
}

pub(crate) fn modified_repair_work_exact(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    base: crate::production::ProductionWork,
    percent: i64,
) -> i128 {
    let government = game.cities.get(city).map_or(0, |c| {
        crate::government::abilities(rules, game, c.owner).map_or(0, |abilities| {
            i64::from(abilities.project_production_percent)
        })
    });
    // Work and both factors use eight fractional bits. Keep that precision
    // through the HP conversion so rounding the displayed yield cannot add HP.
    let work = i128::from(base.nearest_q8().max(0));
    let apply = |work: i128, percent: i64| {
        let factor = (100 + i128::from(percent)).max(0) * 256 / 100;
        work.saturating_mul(factor) / 256
    };
    apply(apply(work, government), percent - government)
}

pub(crate) fn repair_work_hundredths(work: i128) -> i32 {
    (work.saturating_mul(100).saturating_add(128) / 256).min(i128::from(i32::MAX)) as i32
}

pub(crate) fn repair_outer(rules: &Ruleset, game: &mut Game, city: CityId, amount: u32) -> bool {
    let mut done = true;
    for site in completed_sites(rules, game, city).collect::<Vec<_>>() {
        let outer = outer_mut(game, site.id).unwrap();
        outer.damage = outer.damage.saturating_sub(amount).min(site.capacity);
        done &= outer.damage == 0;
    }
    done
}

#[derive(Clone, Debug)]
pub struct CapturePlan {
    pub city: CityId,
    pub previous_owner: PlayerId,
    pub captor: PlayerId,
    pub previous_has_steel: bool,
    pub captor_has_steel: bool,
    pub old_wall_inventory: Vec<(String, crate::model::BuildingStatus)>,
    pub old_parent_capacity: u32,
    pub old_site_plots: Vec<PlotId>,
    pub capacities: Vec<(FortifiedSiteId, u32)>,
}
pub fn capture_plan(rules: &Ruleset, game: &Game, city: CityId, captor: PlayerId) -> CapturePlan {
    let previous_owner = game.cities.get(city).unwrap().owner;
    CapturePlan {
        city,
        previous_owner,
        captor,
        previous_has_steel: steel(game, previous_owner),
        captor_has_steel: steel(game, captor),
        old_wall_inventory: game
            .cities
            .get(city)
            .unwrap()
            .districts
            .iter()
            .filter_map(|id| game.districts.get(*id))
            .flat_map(|d| {
                d.buildings
                    .installed()
                    .filter(|key| wall_family(rules, key))
                    .map(move |key| (key.clone(), d.buildings.status(key).unwrap()))
            })
            .collect(),
        old_parent_capacity: capacity(rules, game, city),
        old_site_plots: sites(game, city)
            .into_iter()
            .filter_map(|id| site(rules, game, id).map(|s| s.plot))
            .collect(),
        capacities: sites(game, city)
            .into_iter()
            .filter_map(|id| site(rules, game, id).map(|s| (id, s.capacity)))
            .collect(),
    }
}
pub fn military_aftermath(rules: &Ruleset, game: &mut Game, plan: &CapturePlan) {
    let city = plan.city;
    let modern = plan.captor_has_steel;
    let district_ids = game.cities.get(city).unwrap().districts.clone();
    for id in district_ids {
        let center = game.districts.get(id).is_some_and(|d| {
            crate::civilization::is_kind(
                rules,
                crate::civilization::ContentKind::District,
                d.kind.as_str(),
                DistrictKind::CityCenter.as_str(),
            )
        });
        if !center {
            continue;
        }
        let keys: Vec<_> = game
            .districts
            .get(id)
            .unwrap()
            .buildings
            .installed()
            .cloned()
            .collect();
        for key in keys {
            let walls = wall_family(rules, &key);
            if walls {
                if !modern {
                    game.districts.get_mut(id).unwrap().buildings.remove(&key);
                    crate::production::discard_building_repair(game, id, &key);
                }
            } else if key != "palace" {
                crate::tactics::pillage_building(rules, game, id, &key);
            }
        }
    }
    for id in sites(game, city) {
        let old_capacity = plan
            .capacities
            .iter()
            .find(|(old, _)| *old == id)
            .map_or(plan.old_parent_capacity, |(_, capacity)| *capacity);
        if let Some(f) = outer_mut(game, id) {
            f.damage = if modern { old_capacity } else { 0 };
        }
    }
}

pub fn district_defense(rules: &Ruleset, game: &Game, district: DistrictId) -> i32 {
    let Some(d) = game.districts.get(district) else {
        return 0;
    };
    let Some(s) = site(rules, game, FortifiedSiteId::District(district)) else {
        return 0;
    };
    let city = game.cities.get(s.city).expect("fortified site's city");
    let baseline = crate::tactics::garrisoned_district_base_strength(rules, game, city, d.plot);
    let policy = crate::modifier::city_policy_defense_strength(rules, game, s.city);
    let palace = if rules.id == STOCK_RULESET_ID
        && crate::civilization::is_kind(
            rules,
            crate::civilization::ContentKind::District,
            d.kind.as_str(),
            DistrictKind::Encampment.as_str(),
        ) {
        crate::capital::palace_defense_strength(game, s.city)
    } else {
        0
    };
    (baseline
        + 3 * i32::from(game.board.get(d.plot).is_some_and(|t| t.hills))
        + if s.remaining > 0 {
            3 * i32::from(crate::tactics::wall_level(game, s.city).min(3))
        } else {
            0
        }
        + policy
        + palace
        + crate::diplomacy::combat_bonus(game, s.city)
        - (100 - s.inner_hp).max(0) / 10)
        .max(1)
}
pub(crate) fn defeat_district(
    rules: &Ruleset,
    game: &mut Game,
    district: DistrictId,
    killer: &crate::engine::defeat::Killer,
    events: &mut Vec<String>,
) {
    let d = game.districts.get_mut(district).unwrap();
    // A placed district carries combat damage in its fortification state.
    if crate::production::district_completed(d) {
        d.pillaged = true;
        let keys: Vec<_> = d.buildings.installed().cloned().collect();
        for key in keys {
            crate::tactics::pillage_building(rules, game, district, &key);
        }
    }
    let d = game.districts.get(district).unwrap();
    let plot = d.plot;
    let owner = game.cities.get(d.city).unwrap().owner;
    defeat_occupants(rules, game, &[plot], owner, killer, events);
}
fn defeat_occupants(
    rules: &Ruleset,
    game: &mut Game,
    plots: &[PlotId],
    owner: PlayerId,
    killer: &crate::engine::defeat::Killer,
    events: &mut Vec<String>,
) {
    let ids: Vec<_> = game
        .units
        .iter()
        .filter(|(id, u)| {
            u.owner == owner
                && plots.contains(&u.plot)
                && (rules.id != crate::content::STOCK_RULESET_ID
                    || !crate::air::deployed(game, *id))
                && rules.units.get_kind(&u.kind).is_some_and(|d| {
                    !matches!(
                        d.class,
                        crate::rules::UnitClass::Civilian | crate::rules::UnitClass::Religious
                    )
                })
        })
        .map(|(id, _)| id)
        .collect();
    defeat_garrison(rules, game, ids, killer, events);
}

pub(crate) fn clear_city_capture_garrisons(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    attacker: UnitId,
    events: &mut Vec<String>,
) {
    let actor = game.units.get(attacker).unwrap().owner;
    let state = game.cities.get(city).unwrap();
    let defender = state.owner;
    let mut plots = vec![state.plot];
    plots.extend(state.districts.iter().filter_map(|&id| {
        let district = game.districts.get(id)?;
        (district.plot != state.plot
            && !district.pillaged
            && rules
                .districts
                .get(district.kind)
                .is_some_and(|def| def.defensible))
        .then_some(district.plot)
    }));
    for plot in plots {
        crate::culture::displace_abstract_city_garrison_people(rules, game, city, plot, events);
        // Clear the default layer, then religious units, then Traders, in
        // reverse plot-entry order within each layer.
        let mut layers = [Vec::new(), Vec::new(), Vec::new()];
        for id in game
            .units
            .ids_at_plot_in_entry_order(plot)
            .into_iter()
            .rev()
        {
            let unit = game.units.get(id).unwrap();
            if unit.owner != defender || unit.hp <= 0 || unit.kind == "spy" {
                continue;
            }
            let layer = if crate::trade::is_trader(&unit.kind) {
                2
            } else if rules
                .units
                .get_kind(&unit.kind)
                .expect("garrison unit definition")
                .class
                == UnitClass::Religious
            {
                1
            } else {
                0
            };
            layers[layer].push(id);
        }
        for id in layers.into_iter().flatten() {
            if crate::culture::retreat_city_garrison_unit(rules, game, id, city, events) {
                continue;
            }
            if crate::tactics::capturable_civilian(rules, game, id) {
                crate::tactics::resolve_hostile_civilian_loss(
                    rules,
                    game,
                    id,
                    Some((actor, attacker)),
                    events,
                );
            } else {
                crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, id);
            }
        }
    }
}

fn defeat_garrison(
    rules: &Ruleset,
    game: &mut Game,
    ids: Vec<UnitId>,
    killer: &crate::engine::defeat::Killer,
    events: &mut Vec<String>,
) {
    for id in ids {
        game.units.get_mut(id).unwrap().hp = 0;
        crate::engine::defeat::resolve(rules, game, id, killer, events);
    }
}
pub(crate) fn defeat_city_occupants(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    old_owner: PlayerId,
    old_site_plots: &[PlotId],
    killer: &crate::engine::defeat::Killer,
    events: &mut Vec<String>,
) {
    // Capture occupancy profile: union old defensive plots and final defensive
    // plots (including newly acquired roles), deduplicated before defeat callbacks.
    let plots: std::collections::BTreeSet<_> = old_site_plots
        .iter()
        .copied()
        .chain(
            sites(game, city)
                .into_iter()
                .filter_map(|id| site(rules, game, id).map(|s| s.plot)),
        )
        .collect();
    defeat_occupants(
        rules,
        game,
        &plots.into_iter().collect::<Vec<_>>(),
        old_owner,
        killer,
        events,
    );
}
pub fn shot_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: FortifiedSiteId,
    target: UnitId,
) -> bool {
    ready_shot(rules, game, actor, id, target).is_some()
}

/// Check the owned site's readiness before applying occupation or target rules.
pub(crate) fn ready_strike_site(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: FortifiedSiteId,
) -> Option<FortifiedSite> {
    let site = site(rules, game, id).filter(|site| {
        site.owner == actor && site.completed && site.inner_hp > 0 && site.remaining > 0
    })?;
    let extra_shots = match id {
        FortifiedSiteId::City(city) => crate::diplomacy::extra_city_ranged_attacks(game, city),
        FortifiedSiteId::District(_) => 0,
    };
    (site.shots_used < 1 + extra_shots).then_some(site)
}

pub(crate) fn ready_shot<'g>(
    rules: &Ruleset,
    game: &'g Game,
    actor: PlayerId,
    id: FortifiedSiteId,
    target: UnitId,
) -> Option<(FortifiedSite, &'g Unit)> {
    let site = ready_strike_site(rules, game, actor, id).filter(|site| {
        !game
            .units
            .iter()
            .any(|(_, u)| u.plot == site.plot && crate::query::at_war(game, actor, u.owner))
    })?;
    let defender = game.units.get(target).filter(|u| {
        rules.units.get_kind(&u.kind).is_some_and(|d| {
            d.melee > 0
                && !matches!(
                    d.class,
                    crate::rules::UnitClass::Civilian
                        | crate::rules::UnitClass::Religious
                        | crate::rules::UnitClass::Support
                )
        }) && !protects(game, u.owner, u.plot)
            && crate::air::ranged_target_allowed(rules, game, target)
            && crate::visibility::unit_visible(rules, game, actor, target)
            && crate::query::at_war(game, actor, u.owner)
            && game
                .board
                .distance(site.plot, u.plot)
                .is_some_and(|n| n <= 2)
            && crate::geography::actor_line_of_sight(game, actor, site.plot, u.plot)
                == crate::geography::Sight::Clear
    })?;
    Some((site, defender))
}

/// Remove dormant recovery investments when the city no longer needs repairs.
pub fn reconcile_recovery(rules: &Ruleset, game: &mut Game, city: CityId) {
    if missing(rules, game, city) != 0 {
        return;
    }
    let Some(c) = game.cities.get_mut(city) else {
        return;
    };
    let commitments: Vec<_> = c
        .production_bank
        .investments
        .iter()
        .filter(|entry| c.production.as_ref() != Some(&entry.item) && recovery(rules, &entry.item))
        .map(|entry| entry.item.clone())
        .collect();
    for item in commitments {
        c.production_bank.remove(&item);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryView {
    pub sites: Vec<FortifiedSite>,
    #[serde(alias = "newest_attack_round")]
    pub newest_damage_turn: Option<u32>,
    pub remaining_work: i32,
    pub unavailable_reason: Option<String>,
    pub selected: bool,
}
pub fn recovery_view(rules: &Ruleset, game: &Game, city: CityId) -> RecoveryView {
    RecoveryView {
        sites: sites(game, city)
            .into_iter()
            .filter_map(|id| site(rules, game, id))
            .filter(|s| s.completed && s.damage > 0)
            .collect(),
        newest_damage_turn: newest_damage_turn(rules, game, city),
        remaining_work: remaining_work(rules, game, city),
        unavailable_reason: recovery_gate(rules, game, city).err(),
        selected: game
            .cities
            .get(city)
            .and_then(|c| c.production.as_ref())
            .is_some_and(|p| recovery(rules, p)),
    }
}
