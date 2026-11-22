//! Shared, deterministic fortification profile. Public prose inspired; not native parity.
use crate::{
    ids::*,
    model::{Game, Production, Terrain, Unit},
    query,
    rules::{Domain, Ruleset},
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
    pub last_attack_round: Option<u32>,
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
    pub last_attack_round: Option<u32>,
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
        last_attack_round: outer.last_attack_round,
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
pub fn record_attack(game: &mut Game, id: FortifiedSiteId) {
    let turn = game.turn;
    if let Some(f) = outer_mut(game, id) {
        f.last_attack_round = Some(turn);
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
    let rolled_amount = |amount| (amount > 0).then_some(i64::from(amount));
    damage_rolled(
        rules,
        game,
        id,
        Damage {
            inner_amount: rolled_amount(hit.inner_amount),
            wall_amount: rolled_amount(hit.wall_amount),
            wall_percent: hit.wall_percent,
            bypass: hit.bypass,
            full_inner: hit.full_inner,
            melee: hit.melee,
        },
    )
}

pub(crate) fn damage_rolled(
    rules: &Ruleset,
    game: &mut Game,
    id: FortifiedSiteId,
    hit: Damage<Option<i64>>,
) -> bool {
    let Damage {
        inner_amount,
        wall_amount,
        wall_percent,
        bypass,
        full_inner,
        melee,
    } = hit;
    let s = site(rules, game, id).expect("validated site");
    let has_wall_layer = s.remaining > 0 && !bypass;
    let inner = inner_amount.map_or(0, |amount| {
        let amount = i128::from(amount);
        let amount = if has_wall_layer && !full_inner {
            // Protection depends on the wall's integrity before this attack.
            amount * i128::from(s.capacity - s.remaining) / i128::from(s.capacity)
        } else {
            amount
        };
        amount.clamp(1, i128::from(i32::MAX)) as i32
    });
    let outer = if has_wall_layer && let Some(amount) = wall_amount {
        let maximum = s.remaining.min(i32::MAX as u32);
        (i128::from(amount) * i128::from(wall_percent) / 100).clamp(1, i128::from(maximum)) as u32
    } else {
        0
    };
    apply_layers(rules, game, id, outer, inner, melee)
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
    outer_mut(game, id).unwrap().damage = s.damage.saturating_add(outer_damage.min(s.remaining));
    set_inner(
        game,
        id,
        s.inner_hp
            .saturating_sub(inner)
            .max(if melee { 0 } else { 1 }),
    );
    record_attack(game, id);
    site(rules, game, id).unwrap().inner_hp == 0
}
pub fn initialize_district(rules: &Ruleset, game: &mut Game, id: DistrictId) {
    let Some(d) = game.districts.get(id) else {
        return;
    };
    let defensible = rules.districts.get(&d.kind).is_some_and(|d| d.defensible);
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
        .is_some_and(|site| site_under_siege(rules, game, id, site.owner, site.plot))
}

fn site_under_siege(
    rules: &Ruleset,
    game: &Game,
    id: FortifiedSiteId,
    owner: PlayerId,
    site_plot: PlotId,
) -> bool {
    if let FortifiedSiteId::City(city) = id
        && crate::diplomacy::prevents_siege(game, city)
    {
        return false;
    }

    let contributes = |id: UnitId, unit: &Unit| {
        unit.hp > 0
            && rules.units.get(&unit.kind).is_some_and(|def| {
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

pub fn recover_inner(rules: &Ruleset, game: &mut Game, id: FortifiedSiteId) {
    let (owner, plot, inner_hp, inner_max) = match id {
        FortifiedSiteId::City(city) => {
            let Some(city) = game.cities.get(city) else {
                return;
            };
            (city.owner, city.plot, city.hp, CITY_INNER_MAX)
        }
        FortifiedSiteId::District(district) => {
            let Some(district) = game.districts.get(district) else {
                return;
            };
            let (Some(fortification), Some(city)) =
                (&district.fortification, game.cities.get(district.city))
            else {
                return;
            };
            (
                city.owner,
                district.plot,
                fortification.inner_hp,
                DISTRICT_INNER_MAX,
            )
        }
    };
    if inner_hp < inner_max
        && !(matches!(id, FortifiedSiteId::District(_))
            && game
                .units
                .iter()
                .any(|(_, unit)| unit.plot == plot && query::at_war(game, owner, unit.owner)))
        && !site_under_siege(rules, game, id, owner, plot)
    {
        set_inner(game, id, (inner_hp + 20).min(inner_max));
    }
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
    matches!(item, Production::Project(k) if rules.projects.get(k).is_some_and(|p| p.recovery == Some(RecoveryProcess::OuterDefenses)))
}
pub fn missing(rules: &Ruleset, game: &Game, city: CityId) -> u32 {
    sites(game, city)
        .into_iter()
        .filter_map(|id| site(rules, game, id))
        .map(|s| s.capacity - s.remaining)
        .fold(0u32, u32::saturating_add)
}
pub fn newest_attack(rules: &Ruleset, game: &Game, city: CityId) -> Option<u32> {
    sites(game, city)
        .into_iter()
        .filter_map(|id| site(rules, game, id)?.last_attack_round)
        .max()
}
pub fn recovery_gate(rules: &Ruleset, game: &Game, city: CityId) -> Result<(), String> {
    if missing(rules, game, city) == 0 {
        return Err("no damaged outer defenses".into());
    }
    if newest_attack(rules, game, city).is_some_and(|t| game.turn.saturating_sub(t) < 3) {
        return Err("outer defenses require three rounds without attack".into());
    }
    Ok(())
}
pub fn remaining_work(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let remainder = game
        .cities
        .get(city)
        .map_or(0, |c| c.outer_repair_remainder);
    (i64::from(missing(rules, game, city)) * 100 - i64::from(remainder))
        .clamp(0, i64::from(i32::MAX)) as i32
}
/// Consume each actual production credit exactly once. Blocked explicit credits become overflow.
pub(crate) fn credit(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    amount: i32,
) -> Result<(), String> {
    if amount < 0 {
        return Err("negative production credit".into());
    }
    if amount == 0 {
        return Ok(());
    }
    if recovery_gate(rules, game, city).is_err() && missing(rules, game, city) > 0 {
        let c = game.cities.get_mut(city).ok_or("unknown city")?;
        c.production_bank.overflow = c.production_bank.overflow.saturating_add(amount);
        return Ok(());
    }
    let mut work = i64::from(amount)
        + i64::from(
            game.cities
                .get(city)
                .ok_or("unknown city")?
                .outer_repair_remainder,
        );
    for id in sites(game, city) {
        let s = site(rules, game, id).unwrap();
        if s.capacity == 0 {
            continue;
        }
        let f = outer_mut(game, id).unwrap();
        f.damage = f.damage.min(s.capacity);
        let hp = (work / 100).min(i64::from(f.damage)) as u32;
        f.damage -= hp;
        work -= i64::from(hp) * 100;
    }
    let done = missing(rules, game, city) == 0;
    let c = game.cities.get_mut(city).unwrap();
    if done {
        let item = c.production.take().ok_or("recovery selection missing")?;
        c.production_bank.remove(&item);
        c.production_bank.overflow = c
            .production_bank
            .overflow
            .saturating_add(work.min(i64::from(i32::MAX)) as i32);
        c.outer_repair_remainder = 0;
        if let Production::Project(k) = &item {
            *c.completed_projects.entry(k.clone()).or_default() += 1;
        }
        let actor = c.owner;
        crate::engine::emit_game_event(
            game,
            crate::engine::GameEvent::ProductionCompleted {
                actor,
                city,
                item,
                source: crate::engine::ProductionSource::Production,
            },
        );
    } else {
        c.outer_repair_remainder = work as u32;
    }
    Ok(())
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
                &d.kind,
                "city_center",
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
            let d = game.districts.get_mut(id).unwrap();
            if walls {
                if !modern {
                    d.buildings.remove(&key);
                }
            } else if key != "palace" {
                d.buildings.set_pillaged(&key, true);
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
    if !modern {
        game.cities.get_mut(city).unwrap().outer_repair_remainder = 0;
    }
}

pub fn district_defense(rules: &Ruleset, game: &Game, district: DistrictId) -> i32 {
    let Some(d) = game.districts.get(district) else {
        return 0;
    };
    let Some(s) = site(rules, game, FortifiedSiteId::District(district)) else {
        return 0;
    };
    // Bounded district profile: historical empire baseline, wall levels, policies,
    // diplomacy and district terrain; no center garrison or Palace substitution.
    let baseline = crate::tactics::empire_melee_baseline(rules, game, s.owner);
    let policy = crate::modifier::city_policy_defense_strength(rules, game, s.city);
    ((baseline - 10).max(0)
        + 3 * i32::from(game.board.get(d.plot).is_some_and(|t| t.hills))
        + if s.remaining > 0 {
            3 * i32::from(crate::tactics::wall_level(game, s.city).min(3))
        } else {
            0
        }
        + policy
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
            d.buildings.set_pillaged(&key, true);
        }
    }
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
        .filter(|(_, u)| {
            u.owner == owner
                && plots.contains(&u.plot)
                && rules.units.get(&u.kind).is_some_and(|d| {
                    !matches!(
                        d.class,
                        crate::rules::UnitClass::Civilian | crate::rules::UnitClass::Religious
                    )
                })
        })
        .map(|(id, _)| id)
        .collect();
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
pub fn observed_protects(
    o: &crate::visibility::Observation,
    owner: PlayerId,
    plot: PlotId,
) -> bool {
    o.cities
        .iter()
        .any(|(_, c)| c.owner == owner && c.plot == plot && c.hp > 0)
        || o.domains.tactics.as_ref().is_some_and(|t| {
            t.fortified_sites
                .values()
                .any(|s| s.owner == owner && s.plot == plot && s.inner_hp > 0)
        })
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

pub(crate) fn ready_shot<'g>(
    rules: &Ruleset,
    game: &'g Game,
    actor: PlayerId,
    id: FortifiedSiteId,
    target: UnitId,
) -> Option<(FortifiedSite, &'g Unit)> {
    let site = site(rules, game, id).filter(|s| {
        s.owner == actor
            && s.completed
            && s.inner_hp > 0
            && s.remaining > 0
            && s.shots_used
                < match id {
                    FortifiedSiteId::City(c) => {
                        1 + crate::diplomacy::extra_city_ranged_attacks(game, c)
                    }
                    _ => 1,
                }
            && !game
                .units
                .iter()
                .any(|(_, u)| u.plot == s.plot && crate::query::at_war(game, actor, u.owner))
    })?;
    let defender = game.units.get(target).filter(|u| {
        rules.units.get(&u.kind).is_some_and(|d| {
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

/// Clear a selected recovery whose extant pools no longer need work. This is
/// invalidation, not a produced completion; only its unspent fraction is returned.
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
        .filter(|entry| recovery(rules, &entry.item))
        .map(|entry| entry.item.clone())
        .collect();
    let selected = c.production.as_ref().is_some_and(|p| recovery(rules, p));
    if !selected && commitments.is_empty() {
        return;
    }
    for item in commitments {
        c.production_bank.remove(&item);
    }
    if selected {
        c.production = None;
    }
    c.production_bank.overflow = c
        .production_bank
        .overflow
        .saturating_add(c.outer_repair_remainder as i32);
    c.outer_repair_remainder = 0;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryView {
    pub sites: Vec<FortifiedSite>,
    pub newest_attack_round: Option<u32>,
    pub remaining_work: i32,
    pub unavailable_reason: Option<String>,
    pub selected: bool,
}
pub fn recovery_view(rules: &Ruleset, game: &Game, city: CityId) -> RecoveryView {
    RecoveryView {
        sites: sites(game, city)
            .into_iter()
            .filter_map(|id| site(rules, game, id))
            .filter(|s| s.completed && s.capacity > 0 && s.remaining < s.capacity)
            .collect(),
        newest_attack_round: newest_attack(rules, game, city),
        remaining_work: remaining_work(rules, game, city),
        unavailable_reason: recovery_gate(rules, game, city).err(),
        selected: game
            .cities
            .get(city)
            .and_then(|c| c.production.as_ref())
            .is_some_and(|p| recovery(rules, p)),
    }
}

/// Visible bars are public; dormant injury, attack history and usage are owner-only.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FortifiedSiteView {
    pub city: CityId,
    pub owner: PlayerId,
    pub plot: PlotId,
    pub inner_hp: i32,
    pub capacity: u32,
    pub remaining: u32,
    pub completed: bool,
    pub owned: Option<FortifiedSite>,
}
pub fn observe_site(
    rules: &Ruleset,
    game: &Game,
    id: FortifiedSiteId,
    actor: PlayerId,
) -> Option<FortifiedSiteView> {
    let s = site(rules, game, id)?;
    Some(FortifiedSiteView {
        city: s.city,
        owner: s.owner,
        plot: s.plot,
        inner_hp: s.inner_hp,
        capacity: s.capacity,
        remaining: s.remaining,
        completed: s.completed,
        owned: (actor == s.owner).then_some(s),
    })
}
