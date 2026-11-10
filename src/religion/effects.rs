use super::*;

pub fn has_belief(game: &Game, religion: ReligionId, key: &str) -> bool {
    has(game, religion, key)
}
pub fn force_majority(game: &mut Game, city: CityId, religion: ReligionId) {
    if game.cities.contains(city) && game.world.religions.contains(religion) {
        effects::initialize_population(game, city);
        let secular = game.systems.religion.secular_pressure[&city];
        pressure(
            game,
            city,
            religion,
            secular.saturating_mul(2).saturating_add(1000),
            100,
        );
    }
}
pub fn production_bonus(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    production: &Production,
) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let p = game.players.get(c.owner).unwrap();
    match production {
        Production::District { .. }
            if p.pantheon.as_deref() == Some("city_patron_goddess")
                && !c.districts.iter().any(|id| {
                    game.districts
                        .get(*id)
                        .is_some_and(|d| rules.districts.get(&d.kind).is_some_and(|v| v.specialty))
                }) =>
        {
            25
        }
        Production::Unit(kind)
            if p.pantheon.as_deref() == Some("god_of_the_forge")
                && rules.units.get(kind).is_some_and(|d| {
                    d.era <= Era::Classical
                        && !matches!(
                            d.class,
                            crate::rules::UnitClass::Civilian
                                | crate::rules::UnitClass::Support
                                | crate::rules::UnitClass::Religious
                        )
                }) =>
        {
            25
        }
        Production::Wonder { kind, .. }
            if p.pantheon.as_deref() == Some("monument_to_the_gods")
                && rules.wonders.get(kind).is_some_and(|w| {
                    w.requirements
                        .technology
                        .as_ref()
                        .and_then(|k| rules.technologies.get(k))
                        .map_or(Era::Ancient, |t| t.era)
                        <= Era::Classical
                        && w.requirements
                            .civic
                            .as_ref()
                            .and_then(|k| rules.civics.get(k))
                            .map_or(Era::Ancient, |t| t.era)
                            <= Era::Classical
                }) =>
        {
            15
        }
        _ => 0,
    }
}
pub fn military_strength_bonus(game: &Game, unit: &Unit, opponent_plot: PlotId) -> i32 {
    if !game.players.contains(unit.owner) {
        return 0;
    }
    let mut bonus = 0;
    if let Some(r) = effective_religion(game, unit.owner) {
        for (_, c) in game
            .cities
            .iter()
            .filter(|(_, c)| majority(c) == Some(r) && near(game, c.plot, opponent_plot, 6))
        {
            if c.owner != unit.owner && has(game, r, "crusade") {
                bonus += 10;
                break;
            }
            if c.owner == unit.owner && has(game, r, "defender_of_the_faith") {
                bonus += 5;
                break;
            }
        }
    }
    bonus
}
pub fn movement_ignores_terrain(game: &Game, unit: &Unit) -> bool {
    unit.religion.is_some_and(|r| {
        has(game, r, "missionary_zeal") && effective_religion(game, unit.owner) == Some(r)
    }) && matches!(
        unit.kind.as_str(),
        "apostle" | "missionary" | "inquisitor" | "guru"
    )
}
pub fn healing_bonus(game: &Game, unit: &Unit) -> i32 {
    let god = game
        .players
        .get(unit.owner)
        .is_some_and(|p| p.pantheon.as_deref() == Some("god_of_healing"));
    let holy = game.districts.iter().any(|(_, d)| {
        d.kind == "holy_site"
            && !d.pillaged
            && near(game, d.plot, unit.plot, 1)
            && game
                .cities
                .get(d.city)
                .is_some_and(|c| c.owner == unit.owner)
    });
    let waters = unit.religion.is_some_and(|r| {
        has(game, r, "holy_waters")
            && effective_religion(game, unit.owner) == Some(r)
            && game.districts.iter().any(|(_, d)| {
                d.kind == "holy_site"
                    && !d.pillaged
                    && near(game, d.plot, unit.plot, 1)
                    && game
                        .cities
                        .get(d.city)
                        .is_some_and(|c| majority(c) == Some(r))
            })
    });
    let chaplain = (unit.religion.is_none() || unit.kind == "warrior_monk")
        && game.units.iter().any(|(_, u)| {
            u.owner == unit.owner
                && u.promotions.contains("chaplain")
                && near(game, u.plot, unit.plot, 1)
        });
    i32::from(god && holy) * 30 + i32::from(waters) * 10 + i32::from(chaplain) * 20
}
pub fn on_military_kill(rules: &Ruleset, game: &mut Game, winner: &Unit, loser: &Unit) {
    if game
        .players
        .get(winner.owner)
        .is_some_and(|p| p.pantheon.as_deref() == Some("god_of_war"))
        && game
            .districts
            .iter()
            .any(|(_, d)| d.kind == "holy_site" && near(game, d.plot, loser.plot, 8))
    {
        let strength = rules
            .units
            .get(&loser.kind)
            .filter(|d| {
                !matches!(
                    d.class,
                    crate::rules::UnitClass::Civilian
                        | crate::rules::UnitClass::Religious
                        | crate::rules::UnitClass::Support
                )
            })
            .map_or(0, |d| d.melee);
        game.players.get_mut(winner.owner).unwrap().faith += strength * 50;
    }
    if winner.kind == "warrior_monk"
        && winner.promotions.contains("disciples")
        && game
            .players
            .get(loser.owner)
            .is_some_and(|p| p.kind != PlayerKind::Barbarian)
        && let Some(r) = winner.religion
    {
        let cities: Vec<_> = game
            .cities
            .iter()
            .filter(|(_, c)| near(game, c.plot, loser.plot, 10))
            .map(|(id, _)| id)
            .collect();
        for c in cities {
            pressure(game, c, r, 250, 0);
        }
    }
}
pub fn on_barbarian_camp_cleared(game: &mut Game, actor: PlayerId, unit: UnitId) {
    if game
        .players
        .get(actor)
        .is_some_and(|p| p.pantheon.as_deref() == Some("initiation_rites"))
    {
        game.players.get_mut(actor).unwrap().faith += 5000;
        if let Some(u) = game.units.get_mut(unit) {
            u.hp = 100;
        }
    }
}
pub fn on_city_founded(game: &mut Game, city: CityId) {
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let owner = c.owner;
    let mut counts = BTreeMap::new();
    for (_, c) in game.cities.iter().filter(|(_, c)| c.owner == owner) {
        if let Some(r) = majority(c) {
            *counts.entry(r).or_insert(0usize) += 1;
        }
    }
    let total = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == owner)
        .count()
        .saturating_sub(1);
    if let Some((&r, _)) = counts.iter().find(|(_, n)| **n > total / 2)
        && has(game, r, "religious_colonization")
    {
        force_majority(game, city, r);
    }
}
pub fn on_envoys_added(game: &mut Game, actor: PlayerId, city_state: PlayerId, count: u32) {
    if let Some(r) = effective_religion(game, actor)
        && has(game, r, "papal_primacy")
    {
        let cities: Vec<_> = game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == city_state)
            .map(|(id, _)| id)
            .collect();
        for c in cities {
            pressure(game, c, r, (count as i32).saturating_mul(200), 0);
        }
    }
}
pub(super) fn initialize_population(game: &mut Game, city: CityId) {
    let pop = game.cities.get(city).unwrap().population;
    game.systems
        .religion
        .secular_pressure
        .entry(city)
        .or_insert((pop as i32).saturating_mul(50));
    game.systems.religion.population.entry(city).or_insert(pop);
}
pub fn on_population_changed(game: &mut Game, city: CityId, old: u32) {
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let pop = c.population;
    let religion = c
        .religion_followers
        .iter()
        .find_map(|(&r, &n)| (n > old / 2).then_some(r));
    game.systems
        .religion
        .secular_pressure
        .entry(city)
        .or_insert((old as i32).saturating_mul(50));
    if pop > old {
        let amount = ((pop - old) as i32).saturating_mul(50);
        if let Some(r) = religion {
            let value = game
                .cities
                .get_mut(city)
                .unwrap()
                .religious_pressure
                .entry(r)
                .or_default();
            *value = value.saturating_add(amount);
        } else {
            let value = game
                .systems
                .religion
                .secular_pressure
                .get_mut(&city)
                .unwrap();
            *value = value.saturating_add(amount);
        }
    }
    game.systems.religion.population.insert(city, pop);
    let secular = game.systems.religion.secular_pressure[&city];
    recompute_with_secular(game.cities.get_mut(city).unwrap(), secular);
    notify_majority_changed(game, city, religion);
}
pub fn loyalty_bonus(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    let Some(r) = game.players.get(c.owner).and_then(|p| p.religion) else {
        return 0;
    };
    if majority(c) == Some(r) { 3 } else { -3 }
}
/// Culture-bomb completed Holy Sites with Warrior Monks, preserving district/wonder plots.
pub fn district_completed(game: &mut Game, city: CityId, district: DistrictId) {
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let owner = c.owner;
    let Some(d) = game.districts.get(district) else {
        return;
    };
    let plot = d.plot;
    if d.kind != "holy_site"
        || !(super::beliefs::follower_belief_active(game, city, "warrior_monks")
            || effective_religion(game, owner).is_some_and(|r| has(game, r, "warrior_monks")))
    {
        return;
    }
    let plots: Vec<_> = game
        .board
        .neighbors(plot)
        .into_iter()
        .filter_map(|p| {
            let tile = game.board.get(p)?;
            if tile.city.is_some()
                || tile.district.is_some()
                || tile
                    .wonder
                    .as_ref()
                    .is_some_and(|k| game.world.wonders.contains_key(k))
                || tile.owner.is_some_and(|other| {
                    other != owner && crate::diplomacy::alliance_no_pressure(game, owner, other)
                })
            {
                return None;
            }
            let destination = game
                .cities
                .iter()
                .filter(|(_, c)| c.owner == owner && near(game, p, c.plot, 3))
                .min_by_key(|(id, c)| (game.board.distance(p, c.plot).unwrap_or(u32::MAX), *id))
                .map(|(id, _)| id)?;
            Some((p, destination))
        })
        .collect();
    for (p, destination) in plots {
        for (_, c) in game.cities.iter_mut() {
            c.territory.remove(&p);
        }
        game.cities
            .get_mut(destination)
            .unwrap()
            .territory
            .insert(p);
        game.board.get_mut(p).unwrap().owner = Some(owner);
    }
}
/// Public pressure addition, used by civilization and city-state abilities.
pub fn add_pressure(game: &mut Game, city: CityId, religion: ReligionId, amount: i32) {
    if game.cities.contains(city) && game.world.religions.contains(religion) && amount >= 0 {
        pressure(game, city, religion, amount, 0);
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Observation {
    pub faith: i32,
    pub purchase_counts: BTreeMap<String, u32>,
    pub extra_promotions: BTreeMap<UnitId, u32>,
    pub secular_pressure: BTreeMap<CityId, i32>,
    pub inquisitions: BTreeSet<ReligionId>,
    pub promotion_cycle: BTreeSet<String>,
    pub worship_construction_era: BTreeMap<CityId, Era>,
    pub surviving_dar_e_mehr: BTreeSet<CityId>,
    pub pending_wonder_units: Vec<PendingReligiousUnit>,
    pub pantheon: Option<String>,
    pub founded_religion: Option<ReligionId>,
    /// Beliefs and founders are public; undiscovered holy-city locations are redacted.
    pub religions: Vec<(ReligionId, Religion)>,
    pub city_majorities: BTreeMap<CityId, Option<ReligionId>>,
    pub own_pressure: BTreeMap<CityId, BTreeMap<ReligionId, i32>>,
    pub pending_promotions: BTreeMap<UnitId, Vec<String>>,
    pub legal_commands: Vec<Command>,
}
pub fn observe(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<Observation> {
    let p = game.players.get(actor)?;
    let religions = game
        .world
        .religions
        .iter()
        .map(|(id, r)| {
            let mut r = r.clone();
            if r.holy_city.is_some_and(|c| {
                game.cities
                    .get(c)
                    .is_none_or(|c| c.owner != actor && !p.visible.contains(&c.plot))
            }) {
                r.holy_city = None;
            }
            (id, r)
        })
        .collect();
    Some(Observation {
        faith: p.faith,
        surviving_dar_e_mehr: game
            .systems
            .religion
            .surviving_dar_e_mehr
            .iter()
            .copied()
            .filter(|c| game.cities.get(*c).is_some_and(|c| c.owner == actor))
            .collect(),
        pending_wonder_units: game
            .systems
            .religion
            .pending_wonder_units
            .iter()
            .filter(|r| r.owner == actor)
            .cloned()
            .collect(),
        extra_promotions: game
            .systems
            .religion
            .extra_promotions
            .iter()
            .filter(|(id, _)| game.units.get(**id).is_some_and(|u| u.owner == actor))
            .map(|(&id, &n)| (id, n))
            .collect(),
        purchase_counts: game
            .systems
            .religion
            .purchase_counts
            .get(&actor)
            .cloned()
            .unwrap_or_default(),
        secular_pressure: game
            .systems
            .religion
            .secular_pressure
            .iter()
            .filter(|(id, _)| game.cities.get(**id).is_some_and(|c| c.owner == actor))
            .map(|(&id, &v)| (id, v))
            .collect(),
        inquisitions: game
            .systems
            .religion
            .inquisitions
            .iter()
            .copied()
            .filter(|r| {
                p.religion == Some(*r)
                    || game
                        .cities
                        .iter()
                        .any(|(_, c)| c.owner == actor && majority(c) == Some(*r))
            })
            .collect(),
        promotion_cycle: game
            .systems
            .religion
            .promotion_cycle
            .get(&actor)
            .cloned()
            .unwrap_or_default(),
        worship_construction_era: game
            .systems
            .religion
            .dar_e_mehr_since
            .iter()
            .filter(|(id, _)| game.cities.get(**id).is_some_and(|c| c.owner == actor))
            .map(|(&id, &v)| (id, v))
            .collect(),
        pantheon: p.pantheon.clone(),
        founded_religion: p.religion,
        religions,
        city_majorities: game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == actor || p.visible.contains(&c.plot))
            .map(|(id, c)| (id, majority(c)))
            .collect(),
        own_pressure: game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == actor)
            .map(|(id, c)| (id, c.religious_pressure.clone()))
            .collect(),
        pending_promotions: game
            .systems
            .religion
            .promotion_choices
            .iter()
            .filter(|(id, _)| game.units.get(**id).is_some_and(|u| u.owner == actor))
            .map(|(&id, _)| (id, super::promotion_choices(game, id)))
            .collect(),
        legal_commands: super::legal_commands(rules, game, actor),
    })
}
pub(super) fn tactical_strength(game: &Game, id: UnitId, target: UnitId, defending: bool) -> i32 {
    let u = game.units.get(id).unwrap();
    let enemy = game.units.get(target).unwrap();
    let mut n = 0;
    let adjacent = game
        .units
        .iter()
        .filter(|(i, v)| {
            *i != id
                && v.owner == u.owner
                && v.religion.is_some()
                && near(game, v.plot, if defending { u.plot } else { enemy.plot }, 1)
        })
        .count() as i32;
    n += adjacent * 2;
    n += movement_bonus(game, u) * 5;
    if u.kind == "inquisitor"
        && game
            .board
            .get(if defending { u.plot } else { enemy.plot })
            .is_some_and(|p| p.owner == Some(u.owner))
    {
        n += 35;
    }
    if defending
        && let Some(r) = u.religion
        && let Some((city, _)) = game
            .cities
            .iter()
            .find(|(_, c)| c.plot == u.plot || c.territory.contains(&u.plot))
        && game
            .cities
            .get(city)
            .is_some_and(|c| majority(c) == Some(r))
    {
        n += if game
            .world
            .religions
            .get(r)
            .is_some_and(|v| v.holy_city == Some(city))
        {
            15
        } else {
            5
        };
    }
    n
}
pub fn on_unit_moved(game: &mut Game) {
    super::promotions::refresh_pilgrims(game);
}
pub fn religion_limit(game: &Game) -> usize {
    game.max_religions
        .unwrap_or_else(|| game.map_size.religion_limit()) as usize
}
/// Founded faith normally; Mvemba receives all beliefs of the empire's majority faith.
pub fn effective_religion(game: &Game, actor: PlayerId) -> Option<ReligionId> {
    let p = game.players.get(actor)?;
    if p.religion.is_some() {
        return p.religion;
    }
    if p.leader != "mvemba_a_nzinga" {
        return None;
    }
    let mut counts = BTreeMap::new();
    let mut total = 0;
    for (_, c) in game.cities.iter().filter(|(_, c)| c.owner == actor) {
        total += 1;
        if let Some(r) = majority(c) {
            *counts.entry(r).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .find_map(|(r, n)| (n > total / 2).then_some(r))
}
/// Free apostles use the same pending promotion contract as purchased apostles.
pub fn unit_created(game: &mut Game, unit: UnitId, city: CityId) {
    let Some(u) = game.units.get(unit) else {
        return;
    };
    let actor = u.owner;
    let kind = u.kind.clone();
    if !matches!(
        kind.as_str(),
        "apostle" | "missionary" | "inquisitor" | "guru" | "warrior_monk"
    ) || !game.systems.religion.initialized_units.insert(unit)
    {
        return;
    }
    let religion = game
        .cities
        .get(city)
        .and_then(majority)
        .or_else(|| effective_religion(game, actor));
    let policy_charges: u32 = crate::ordinary_content::active_policy_effects(game, actor)
        .filter_map(|e| {
            if let crate::ordinary_content::PolicyEffect::ReligiousCharges(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .sum();
    let policy_charges = if matches!(
        kind.as_str(),
        "apostle" | "missionary" | "inquisitor" | "guru"
    ) {
        policy_charges.saturating_sub(crate::environment::unit_charge_bonus(game, actor, &kind))
    } else {
        0
    };
    let bonus = policy_charges
        + if matches!(kind.as_str(), "apostle" | "missionary") {
            u32::from(building(game, city, "mosque"))
                + u32::from(owns_wonder(game, actor, "hagia_sophia"))
        } else {
            0
        };
    let u = game.units.get_mut(unit).unwrap();
    if u.religion.is_none() {
        u.religion = religion;
    }
    if u.religious_strength == 0 {
        u.religious_strength = match kind.as_str() {
            "apostle" => 110,
            "missionary" => 100,
            "inquisitor" => 70,
            "guru" => 90,
            _ => 0,
        };
    }
    u.charges = u.charges.saturating_add(bonus);
    if kind == "apostle" {
        let extra = crate::diplomacy::religious_extra_promotions(game, city, "apostle");
        game.systems.religion.extra_promotions.insert(unit, extra);
        super::promotions::offer(game, actor, unit);
    }
}

/// Prune sidecars after razing cities or removing units through another domain.
pub fn reconcile(game: &mut Game) {
    let cities: BTreeSet<_> = game.cities.ids().collect();
    let units: BTreeSet<_> = game.units.ids().collect();
    for (_, r) in game.world.religions.iter_mut() {
        if r.holy_city.is_some_and(|c| !cities.contains(&c)) {
            r.holy_city = None;
        }
    }
    let r = &mut game.systems.religion;
    r.dar_e_mehr_since.retain(|c, _| cities.contains(c));
    r.surviving_dar_e_mehr.retain(|c| cities.contains(c));
    r.secular_pressure.retain(|c, _| cities.contains(c));
    r.population.retain(|c, _| cities.contains(c));
    r.fractional_pressure.retain(|c, _| cities.contains(c));
    r.promotion_choices.retain(|u, _| units.contains(u));
    r.extra_promotions.retain(|u, _| units.contains(u));
    r.initialized_units.retain(|u| units.contains(u));
    r.indulgence_cities
        .retain(|(u, c)| units.contains(u) && cities.contains(c));
    let changes: Vec<_> = game
        .cities
        .iter()
        .filter_map(|(id, c)| {
            game.systems
                .religion
                .population
                .get(&id)
                .copied()
                .filter(|old| *old != c.population)
                .map(|old| (id, old))
        })
        .collect();
    for (id, old) in changes {
        on_population_changed(game, id, old);
    }
    for id in cities {
        initialize_population(game, id);
    }
}
pub(super) fn friendly_religious(game: &Game, actor: PlayerId, unit: &Unit) -> bool {
    matches!(
        unit.kind.as_str(),
        "apostle" | "missionary" | "inquisitor" | "guru"
    ) && (unit.owner == actor
        || game
            .diplomacy
            .relation(actor, unit.owner)
            .is_some_and(|r| r.alliance))
}
/// Preserve this worship building when a disaster pillages its surrounding district.
pub fn on_natural_disaster_district_pillaged(game: &mut Game, district: DistrictId) {
    if let Some(d) = game.districts.get(district)
        && !d.pillaged
        && d.buildings.contains("dar_e_mehr")
    {
        game.systems.religion.surviving_dar_e_mehr.insert(d.city);
    }
}
/// Military pillaging can destroy the building that survived a prior disaster.
pub fn on_military_district_pillaged(game: &mut Game, district: DistrictId) {
    if let Some(d) = game.districts.get(district) {
        game.systems.religion.surviving_dar_e_mehr.remove(&d.city);
    }
}
pub(super) fn owns_wonder(game: &Game, owner: PlayerId, key: &str) -> bool {
    game.world
        .wonders
        .get(key)
        .and_then(|c| game.cities.get(*c))
        .is_some_and(|c| c.owner == owner)
}
pub fn movement_bonus(game: &Game, unit: &Unit) -> i32 {
    i32::from(
        matches!(
            unit.kind.as_str(),
            "apostle" | "missionary" | "guru" | "inquisitor"
        ) && owns_wonder(game, unit.owner, "meenakshi_temple")
            && game.units.iter().any(|(_, u)| {
                u.owner == unit.owner
                    && u.kind == "guru"
                    && u.plot != unit.plot
                    && near(game, u.plot, unit.plot, 1)
            }),
    )
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingReligiousUnit {
    pub owner: PlayerId,
    pub city: CityId,
    pub kind: String,
    pub count: u32,
}
pub fn wonder_completed(rules: &Ruleset, game: &mut Game, city: CityId, key: &str) {
    let Some(c) = game.cities.get(city) else {
        return;
    };
    let actor = c.owner;
    if !matches!(
        key,
        "hagia_sophia" | "meenakshi_temple" | "mahabodhi_temple" | "mont_st_michel"
    ) || !game.systems.religion.wonder_rewards.insert(key.into())
    {
        return;
    }
    if key == "hagia_sophia" {
        for (_, u) in game.units.iter_mut().filter(|(_, u)| {
            u.owner == actor && matches!(u.kind.as_str(), "apostle" | "missionary")
        }) {
            u.charges = u.charges.saturating_add(1);
        }
    }
    if key == "mahabodhi_temple" || key == "meenakshi_temple" {
        game.systems
            .religion
            .pending_wonder_units
            .push(PendingReligiousUnit {
                owner: actor,
                city,
                kind: if key == "mahabodhi_temple" {
                    "apostle"
                } else {
                    "guru"
                }
                .into(),
                count: 2,
            });
        grant_pending_wonder_units(rules, game);
    }
    if key == "mont_st_michel" {
        super::promotions::refresh_pilgrims(game);
    }
}
pub(super) fn grant_pending_wonder_units(rules: &Ruleset, game: &mut Game) {
    let pending = std::mem::take(&mut game.systems.religion.pending_wonder_units);
    for mut reward in pending {
        if game
            .cities
            .get(reward.city)
            .is_none_or(|c| c.owner != reward.owner)
        {
            if let Some(city) = game
                .players
                .get(reward.owner)
                .and_then(|p| p.capital)
                .filter(|c| game.cities.get(*c).is_some_and(|c| c.owner == reward.owner))
                .or_else(|| {
                    game.cities
                        .iter()
                        .find(|(_, c)| c.owner == reward.owner)
                        .map(|(id, _)| id)
                })
            {
                reward.city = city;
            } else {
                game.systems.religion.pending_wonder_units.push(reward);
                continue;
            }
        }
        while reward.count > 0 {
            let Some(plot) = crate::query::deployment_plot(rules, game, reward.city, &reward.kind)
            else {
                break;
            };
            let id = crate::engine::create_unit_in_city(
                rules,
                game,
                reward.owner,
                &reward.kind,
                plot,
                reward.city,
            );
            unit_created(game, id, reward.city);
            reward.count -= 1;
        }
        if reward.count > 0 {
            game.systems.religion.pending_wonder_units.push(reward);
        }
    }
}
pub fn wonder_allowed(game: &Game, city: CityId, key: &str, plot: PlotId) -> Result<(), String> {
    if !matches!(
        key,
        "hagia_sophia" | "meenakshi_temple" | "mahabodhi_temple" | "mont_st_michel"
    ) {
        return Ok(());
    }
    let c = game.cities.get(city).ok_or("unknown city")?;
    let p = game.board.get(plot).ok_or("unknown plot")?;
    if key == "mont_st_michel" {
        return if matches!(p.feature, Some(Feature::Marsh | Feature::Floodplains)) {
            Ok(())
        } else {
            Err("Mont St. Michel requires marsh or floodplains".into())
        };
    }
    if game
        .players
        .get(c.owner)
        .is_none_or(|p| p.religion.is_none())
    {
        return Err("religious wonder requires a founded religion".into());
    }
    if !c.districts.iter().any(|id| {
        game.districts.get(*id).is_some_and(|d| {
            d.kind == "holy_site"
                && !d.pillaged
                && near(game, d.plot, plot, 1)
                && (key != "mahabodhi_temple" || d.buildings.contains("temple"))
        })
    }) {
        return Err("adjacent Holy Site (with temple for Mahabodhi) required".into());
    }
    if key == "mahabodhi_temple" && p.feature != Some(Feature::Woods) {
        return Err("Mahabodhi Temple requires woods".into());
    }
    if key == "hagia_sophia" && p.hills {
        return Err("Hagia Sophia requires flat land".into());
    }
    Ok(())
}
/// Religious healing runs before the owner's movement and attack counters reset.
pub fn on_unit_turn(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let Some(u) = game.units.get(id) else { return };
    if !matches!(
        u.kind.as_str(),
        "apostle" | "missionary" | "inquisitor" | "guru"
    ) || u.hp >= 100
    {
        return;
    }
    let owner = u.owner;
    let plot = u.plot;
    let not_attacked = u.attacks_remaining > 0;
    let stationary = crate::query::unit_stats(rules, game, id)
        .is_some_and(|stats| u.movement == stats.movement)
        || u.asleep
        || u.fortified;
    let holy = if stationary && not_attacked {
        game.districts
            .iter()
            .filter(|(_, d)| {
                d.kind == "holy_site"
                    && !d.pillaged
                    && near(game, plot, d.plot, 1)
                    && game.cities.get(d.city).is_some_and(|c| c.owner == owner)
            })
            .map(|(_, d)| {
                let adjacency =
                    crate::query::district_adjacency(rules, game, d.plot, &d.kind).faith;
                let buildings: i32 = d
                    .buildings
                    .iter()
                    .filter_map(|k| rules.buildings.get(k))
                    .map(|b| b.yields.faith)
                    .sum();
                let age = if d.buildings.contains("dar_e_mehr") {
                    game.systems
                        .religion
                        .dar_e_mehr_since
                        .get(&d.city)
                        .map_or(0, |e| (game.world.era as i32 - *e as i32).max(0) * 100)
                } else {
                    0
                };
                ((adjacency + buildings + age).max(0) * 3 / 100).max(0)
            })
            .max()
            .unwrap_or(0)
    } else {
        0
    };
    let monastery = i32::from(
        not_attacked
            && game.board.get(plot).is_some_and(|p| {
                p.owner.is_some_and(|other| {
                    other == owner
                        || game
                            .diplomacy
                            .relation(owner, other)
                            .is_some_and(|r| r.alliance)
                }) && p
                    .improvement
                    .as_ref()
                    .is_some_and(|i| i.kind == "monastery" && !i.pillaged)
            }),
    ) * 15;
    let bonuses = if not_attacked {
        healing_bonus(game, u)
    } else {
        0
    };
    let heal = holy + monastery + bonuses + crate::geography::healing_bonus(game, id);
    let u = game.units.get_mut(id).unwrap();
    u.hp = (u.hp + heal).min(100);
}
