//! Shared city strength queries; historical army strength survives unit loss.
use super::*;
use crate::rules::UnitDef;

pub fn formation_base_strength(game: &Game, id: UnitId) -> i32 {
    formation_strength(formation(game, id))
}

pub(crate) fn formation_strength(size: u8) -> i32 {
    match size {
        2 => 10,
        3 => 17,
        _ => 0,
    }
}
fn base_melee(game: &Game, id: UnitId, u: &Unit, def: &UnitDef) -> i32 {
    crate::diplomacy::live_unit_melee(game, &u.kind, u.owner, def.melee)
        + formation_base_strength(game, id)
}

fn owned_non_air_units<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
) -> impl Iterator<Item = (UnitId, &'a Unit, &'a UnitDef)> {
    game.players
        .get(owner)
        .into_iter()
        .flat_map(|player| player.units.iter().copied())
        .filter_map(move |id| {
            let unit = game.units.get(id).filter(|unit| unit.owner == owner)?;
            let def = rules
                .units
                .get(unit.kind.as_str())
                .filter(|def| def.domain != Domain::Air)?;
            Some((id, unit, def))
        })
}

pub(crate) fn historical_district_base_strength(game: &Game, city: &City) -> i32 {
    let owner = if game
        .players
        .get(city.owner)
        .is_some_and(|p| p.kind == PlayerKind::FreeCities)
    {
        city.founder
    } else {
        city.owner
    };
    game.systems
        .tactics
        .strongest_melee
        .get(&owner)
        .copied()
        .unwrap_or(0)
        .saturating_sub(10)
}

pub(crate) fn garrisoned_district_base_strength(
    rules: &Ruleset,
    game: &Game,
    city: &City,
    plot: PlotId,
) -> i32 {
    let garrison = owned_non_air_units(rules, game, city.owner)
        .filter(|(_, unit, _)| {
            unit.plot == plot && unit.hp > 0 && !unit.embarked && military(rules, unit)
        })
        .map(|(id, unit, def)| (id, unit, base_melee(game, id, unit, def)))
        .reduce(|best, candidate| {
            if candidate.2 > best.2 {
                candidate
            } else {
                best
            }
        })
        .map_or(0, |(id, unit, strength)| {
            strength - crate::query::unit_injury_penalty(rules, game, id, unit)
        });
    historical_district_base_strength(game, city).max(garrison)
}

fn city_damage_penalty(hp: i32) -> i32 {
    // Round to the nearest strength point per 10% of the 200 garrison HP lost.
    (200 - hp.clamp(0, 200) + 10) / 20
}

fn strongest_city_garrison<'a>(
    rules: &Ruleset,
    game: &'a Game,
    residents: &[UnitId],
    include_air: bool,
) -> Option<(UnitId, &'a Unit, i32)> {
    residents
        .iter()
        .filter_map(|&id| {
            let unit = game.units.get(id)?;
            let def = rules.units.get(unit.kind.as_str())?;
            if unit.hp <= 0
                || crate::query::stacking_layer(def.class) != 0
                || (!include_air && def.domain == Domain::Air)
            {
                return None;
            }
            Some((id, unit, base_melee(game, id, unit, def)))
        })
        .reduce(|best, candidate| {
            if candidate.2 > best.2 {
                candidate
            } else {
                best
            }
        })
}

fn garrison_injury_reduction(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> i32 {
    if ignores_wounded_penalty(game, id) {
        return 100;
    }
    crate::query::injury_reduction_percent(rules, game, unit.owner)
}

fn wounded_garrison_strength(
    rules: &Ruleset,
    game: &Game,
    (id, unit, strength): (UnitId, &Unit, i32),
) -> CombatStrength {
    CombatStrength::from(strength).with_injury(
        100 - unit.hp.clamp(0, 100),
        garrison_injury_reduction(rules, game, id, unit),
    )
}

fn district_city_strength(rules: &Ruleset, district: &District) -> i32 {
    let kind = district.kind;
    let Some(definition) = rules.districts.get(kind) else {
        return 0;
    };
    definition.city_strength_modifier.unwrap_or_else(|| {
        let family = rules
            .unique_content
            .get(kind.as_str())
            .and_then(|u| u.replaces.as_deref())
            .unwrap_or(kind.as_str());
        match DistrictKind::from_key(family) {
            Some(
                DistrictKind::Aerodrome
                | DistrictKind::Campus
                | DistrictKind::CommercialHub
                | DistrictKind::DiplomaticQuarter
                | DistrictKind::Encampment
                | DistrictKind::EntertainmentComplex
                | DistrictKind::GovernmentPlaza
                | DistrictKind::Harbor
                | DistrictKind::HolySite
                | DistrictKind::IndustrialZone
                | DistrictKind::Neighborhood
                | DistrictKind::Spaceport
                | DistrictKind::TheaterSquare
                | DistrictKind::WaterPark,
            ) => 2,
            _ => 0,
        }
    })
}

fn city_defense(rules: &Ruleset, game: &Game, city: CityId) -> CombatStrength {
    let Some(c) = game.cities.get(city) else {
        return 0.into();
    };
    let Some(p) = game.players.get(c.owner) else {
        return 0.into();
    };
    let residents = game.units.ids_at_plot_in_entry_order(c.plot);
    let garrison = strongest_city_garrison(rules, game, &residents, false);
    let garrison_strength = garrison.map_or(0.into(), |garrison| {
        wounded_garrison_strength(rules, game, garrison)
    });
    let baseline = garrison_strength.max(historical_district_base_strength(game, c).into());
    let modifiers = city_defense_modifiers(rules, game, city, c, p.kind, DefenseUse::Combat);
    let damage_percent = (200 - c.hp.clamp(0, 200)) / 2;
    let defense = baseline.with_modifiers(modifiers);
    if damage_percent == 0 {
        return defense;
    }
    let injury_reduction = strongest_city_garrison(rules, game, &residents, true)
        .map_or(0, |(id, unit, _)| {
            garrison_injury_reduction(rules, game, id, unit)
        });
    defense.with_injury(damage_percent, injury_reduction)
}

#[derive(Clone, Copy)]
enum DefenseUse {
    Combat,
    Threat,
    Assault { outer_remaining: bool },
}

impl DefenseUse {
    fn installed_bonus(self, value: i32) -> i64 {
        i64::from(match self {
            Self::Combat => value,
            Self::Threat | Self::Assault { .. } => value.max(0),
        })
    }
}

fn city_defense_modifiers(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    c: &City,
    owner_kind: PlayerKind,
    purpose: DefenseUse,
) -> i64 {
    let districts = || c.districts.iter().filter_map(|id| game.districts.get(*id));
    let district_bonus = districts()
        .filter(|district| crate::production::district_operational(district))
        .map(|district| purpose.installed_bonus(district_city_strength(rules, district)))
        .sum::<i64>();
    let outer_remaining = match purpose {
        DefenseUse::Assault { outer_remaining } => outer_remaining,
        _ => fortifications::city_remaining(rules, game, city) > 0,
    };
    let outer_bonus = if outer_remaining {
        let wall_strength = districts()
            .flat_map(|district| district.buildings.installed())
            .filter_map(|kind| {
                rules
                    .buildings
                    .get(kind)
                    .map(|definition| (kind, definition))
            })
            .map(|(kind, definition)| {
                let strength = definition
                    .outer_defense_strength
                    .unwrap_or_else(|| 3 * i32::from(fortifications::wall_family(rules, kind)));
                if matches!(purpose, DefenseUse::Threat) {
                    i64::from(strength.max(0))
                } else {
                    i64::from(strength)
                }
            })
            .sum::<i64>();
        if wall_strength > 0 || matches!(purpose, DefenseUse::Threat) {
            wall_strength
                + i64::from(crate::modifier::city_policy_defense_strength(
                    rules, game, city,
                ))
        } else if matches!(purpose, DefenseUse::Assault { .. }) {
            0
        } else {
            wall_strength
        }
    } else {
        0
    };
    let envoy_bonus = if owner_kind == PlayerKind::CityState {
        i64::from(crate::diplomacy::max_effective_envoys_received(
            game, c.owner,
        ))
    } else {
        0
    };
    outer_bonus
        + district_bonus
        + envoy_bonus
        + i64::from(crate::capital::palace_defense_strength(game, city))
        + i64::from(crate::diplomacy::combat_bonus(game, city))
}

pub(crate) struct SampledDistrictDefense {
    pub(crate) defense: CombatStrength,
    pub(crate) walled_defense: CombatStrength,
    pub(crate) strike: i32,
}

pub(crate) fn sample_district_defense(
    rules: &Ruleset,
    game: &Game,
    id: DistrictId,
) -> Option<SampledDistrictDefense> {
    if rules.id != crate::content::STOCK_RULESET_ID {
        return None;
    }
    let district = game.districts.get(id)?;
    let city = game.cities.get(district.city)?;
    let owner = game.players.get(city.owner)?;
    let definition = rules.districts.get(district.kind)?;
    let tile = game.board.get(district.plot)?;
    if tile.district != Some(id) {
        return None;
    }
    // The City Center has its own site in Game. Other districts use the
    // ruleset's defensible flag for a district with a Garrison.
    let site = if district.kind == DistrictKind::CityCenter && city.plot == district.plot {
        FortifiedSiteId::City(district.city)
    } else if definition.defensible {
        FortifiedSiteId::District(id)
    } else {
        return None;
    };
    let outer_remaining =
        fortifications::site(rules, game, site).is_some_and(|site| site.remaining > 0);
    let baseline = CombatStrength::from(historical_district_base_strength(game, city));
    let garrison = game
        .units
        .ids_at_plot_in_entry_order(district.plot)
        .into_iter()
        .filter_map(|id| {
            let unit = game.units.get(id)?;
            let def = rules.units.get(unit.kind.as_str())?;
            if unit.hp <= 0
                || def.domain == Domain::Air
                || rules.stock_unit_location_layer(&unit.kind)
                    != Some(crate::rules::StockUnitLocationLayer::Main)
            {
                return None;
            }
            let strengths = stock_raw_combat_strengths(rules, game, id, unit, def);
            strengths.is_combat().then_some((id, unit, strengths.melee))
        })
        // Rank unwounded strength in plot entry order, then account for the winner's wounds.
        .reduce(|first, next| if next.2 > first.2 { next } else { first });
    let garrison_strength = garrison.map_or(baseline, |garrison| {
        wounded_garrison_strength(rules, game, garrison)
    });
    let defense = baseline
        .max(garrison_strength)
        .with_modifiers(city_defense_modifiers(
            rules,
            game,
            district.city,
            city,
            owner.kind,
            DefenseUse::Assault { outer_remaining },
        ));
    let (walled_defense, strike) = if outer_remaining {
        (
            defense,
            uninjured_city_ranged_strength(rules, game, district.city, city.owner),
        )
    } else {
        (0.into(), 0)
    };
    Some(SampledDistrictDefense {
        defense,
        walled_defense,
        strike,
    })
}

pub(crate) struct CityDefenseForThreat {
    pub(crate) without_garrison: i32,
    pub(crate) modifiers_with_garrison: CombatStrength,
}

pub(crate) fn city_defense_for_threat(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> Option<CityDefenseForThreat> {
    let c = game.cities.get(city)?;
    let owner = game.players.get(c.owner)?;
    let baseline = historical_district_base_strength(game, c);
    let modifiers = city_defense_modifiers(rules, game, city, c, owner.kind, DefenseUse::Threat);
    let without_garrison = CombatStrength::from(baseline)
        .with_modifiers(modifiers)
        .rounded();
    let residents = game.units.ids_at_plot_in_entry_order(c.plot);
    let garrison = strongest_city_garrison(rules, game, &residents, false);
    let garrison_strength = garrison.map_or(baseline.into(), |garrison| {
        wounded_garrison_strength(rules, game, garrison)
    });
    let modifiers_with_garrison = garrison_strength
        .max(baseline.into())
        .with_modifiers(modifiers - i64::from(baseline));
    Some(CityDefenseForThreat {
        without_garrison,
        modifiers_with_garrison,
    })
}

pub fn city_defense_strength(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    city_defense(rules, game, city).rounded()
}

pub(crate) fn city_defense_in_combat(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    attacker: UnitId,
    context: &CombatContext,
) -> CombatStrength {
    let river = context.method == AttackMethod::Melee
        && game.board.is_river_crossing(context.from, context.to)
        && !amphibious(game, attacker);
    city_defense(rules, game, city).with_modifiers(i64::from(
        plot_defense(game, context.to) + 5 * i32::from(river),
    ))
}
pub fn city_ranged_strength(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    uninjured_city_ranged_strength(rules, game, city, c.owner) - city_damage_penalty(c.hp)
}

pub(super) fn uninjured_city_ranged_strength(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    owner: PlayerId,
) -> i32 {
    let recorded = game
        .systems
        .tactics
        .strongest_ranged
        .get(&owner)
        .copied()
        .unwrap_or(0);
    let strongest = if rules.id == crate::content::STOCK_RULESET_ID {
        recorded
    } else {
        owned_non_air_units(rules, game, owner)
            .filter(|(_, _, d)| d.ranged > 0)
            .map(|(id, _, d)| d.ranged + formation_base_strength(game, id))
            .fold(recorded, i32::max)
    };
    strongest.max(3) + crate::modifier::city_policy_ranged_strike_strength(rules, game, city)
}
pub fn record_unit_strength(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let placed = game.units.get(id);
    let Some((owner, kind, size)) = placed
        .map(|unit| (unit.owner, &unit.kind, formation(game, id)))
        .or_else(|| {
            game.units
                .unplaced(id)
                .map(|unit| (unit.owner, &unit.kind, unit.formation.size()))
        })
    else {
        return;
    };
    let Some(d) = rules.units.get_kind(kind) else {
        return;
    };
    if !crate::formation_production::eligible(d) {
        return;
    }
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let mut bonus = formation_strength(size);
    if stock
        && d.domain == Domain::Land
        && let Some(player) = game.players.get(owner)
    {
        bonus += crate::civilization::complete::formation_strength_bonus(rules, player, size);
    }
    // A placed stock unit can have a different melee base while embarked.
    let melee = if stock && let Some(unit) = placed {
        crate::query::unit_base_melee_defense(game, unit, d)
    } else {
        crate::diplomacy::live_unit_melee(game, kind.as_str(), owner, d.melee)
    };
    let entry = game
        .systems
        .tactics
        .strongest_melee
        .entry(owner)
        .or_default();
    *entry = (*entry).max(melee.saturating_add(bonus));
    if d.ranged > 0 {
        let entry = game
            .systems
            .tactics
            .strongest_ranged
            .entry(owner)
            .or_default();
        *entry = (*entry).max(d.ranged.saturating_add(bonus));
    }
}
