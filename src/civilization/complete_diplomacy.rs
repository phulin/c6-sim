//! Contextual civilization diplomacy rules.
use super::*;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;

/// Cyrus retains the Surprise declaration identity but pays Formal-war penalties.
pub fn effective_war_penalties(
    g: &Game,
    actor: PlayerId,
    casus: crate::diplomacy::CasusBelli,
) -> crate::diplomacy::CasusBelli {
    if casus == crate::diplomacy::CasusBelli::Surprise
        && identity(g, actor).is_some_and(|(_, leader)| leader == Some(LeaderKind::Cyrus))
    {
        crate::diplomacy::CasusBelli::Formal
    } else {
        casus
    }
}

pub fn war_allowed(
    g: &Game,
    actor: PlayerId,
    target: PlayerId,
    casus: crate::diplomacy::CasusBelli,
) -> Result<(), String> {
    if casus == crate::diplomacy::CasusBelli::Surprise
        && (identity(g, actor).is_some_and(|(c, _)| c == Some(CivilizationKind::Canada))
            || identity(g, target).is_some_and(|(c, _)| c == Some(CivilizationKind::Canada)))
    {
        return Err("Canada cannot declare or receive Surprise Wars".into());
    }
    if g.players
        .get(target)
        .is_some_and(|p| p.kind == PlayerKind::CityState)
        && identity(g, actor).is_some_and(|(c, _)| c == Some(CivilizationKind::Canada))
    {
        return Err("Canada cannot declare war on city-states".into());
    }
    Ok(())
}

pub fn early_casus(
    g: &Game,
    actor: PlayerId,
    casus: crate::diplomacy::CasusBelli,
) -> Option<crate::research::membership::CivicId> {
    let (_, l) = identity(g, actor)?;
    match (l, casus) {
        (Some(LeaderKind::RobertTheBruce), crate::diplomacy::CasusBelli::Liberation) => {
            Some(crate::research::membership::CivicId::DefensiveTactics)
        }
        (Some(LeaderKind::Chandragupta), crate::diplomacy::CasusBelli::TerritorialExpansion) => {
            Some(crate::research::membership::CivicId::MilitaryTraining)
        }
        _ => None,
    }
}

pub fn casus_declared(g: &mut Game, actor: PlayerId, casus: crate::diplomacy::CasusBelli) {
    let Some((_, l)) = identity(g, actor) else {
        return;
    };
    let state = g.systems.civilization.players.entry(actor).or_default();
    if l == Some(LeaderKind::RobertTheBruce) && casus == crate::diplomacy::CasusBelli::Liberation {
        state.bonus_until = g.turn + 10;
        state.movement_until = g.turn + 10;
    }
    if l == Some(LeaderKind::Cyrus) && casus == crate::diplomacy::CasusBelli::Surprise {
        state.movement_until = g.turn + 10;
    }
    if l == Some(LeaderKind::Chandragupta)
        && casus == crate::diplomacy::CasusBelli::TerritorialExpansion
    {
        state.combat_until = g.turn + 10;
        state.movement_until = g.turn + 10;
    }
}

pub fn visibility_bonus(g: &Game, actor: PlayerId, target: PlayerId) -> i32 {
    let Some((c, l)) = identity(g, actor) else {
        return 0;
    };
    i32::from(l == Some(LeaderKind::CatherineDeMedici))
        + i32::from(
            c == Some(CivilizationKind::Mongolia)
                && g.cities
                    .iter()
                    .any(|(city, c)| c.owner == target && crate::trade::has_post(g, city, actor)),
        )
}

pub fn visibility_strength_multiplier(g: &Game, actor: PlayerId) -> i32 {
    if identity(g, actor).is_some_and(|(c, _)| c == Some(CivilizationKind::Mongolia)) {
        6
    } else {
        3
    }
}

pub fn weariness_percent(g: &Game, actor: PlayerId, target: PlayerId) -> i32 {
    if identity(g, actor).is_some_and(|(_, l)| l == Some(LeaderKind::Alexander)) {
        0
    } else if identity(g, target).is_some_and(|(_, l)| l == Some(LeaderKind::Gandhi)) {
        200
    } else {
        100
    }
}

pub fn alliance_experience_percent(g: &Game, a: PlayerId, b: PlayerId) -> i32 {
    if identity(g, a).is_some_and(|(_, l)| l == Some(LeaderKind::Cleopatra))
        || identity(g, b).is_some_and(|(_, l)| l == Some(LeaderKind::Cleopatra))
    {
        200
    } else {
        100
    }
}

/// Conquest population policy, evaluated before citizen/follower normalization.
/// The installed ability governs this even for custom civilization definitions.
/// Ordinary capture loses a quarter of the population, rounded down.
pub fn conquest_population(r: &Ruleset, g: &Game, captor: PlayerId, population: u32) -> u32 {
    if owns(r, g, captor, Trait::GreatTurkishBombard) {
        population
    } else {
        (population - population / 4).max(1)
    }
}

/// Foreign founding is civilization identity, not player identity: duplicate
/// civilization players do not count as foreign founders. Missing founders do
/// not establish eligibility. No ownership-dependent rewards are persisted.
pub fn foreign_founded_bombard_city(r: &Ruleset, g: &Game, id: CityId) -> bool {
    let Some(c) = g.cities.get(id) else {
        return false;
    };
    let Some(owner) = g.players.get(c.owner) else {
        return false;
    };
    has(r, owner, Trait::GreatTurkishBombard)
        && g.players
            .get(c.founder)
            .is_some_and(|founder| founder.civilization != owner.civilization)
}

pub fn loyalty(r: &Ruleset, g: &Game, id: CityId) -> i32 {
    let Some(c) = g.cities.get(id) else { return 0 };
    let Some(p) = g.players.get(c.owner) else {
        return 0;
    };
    let mut n = crate::query::improvement_adjacency::city_loyalty(r, g, id);
    n += if foreign_founded_bombard_city(r, g, id) {
        4
    } else {
        0
    };
    if has(r, p, Trait::Emancipation) {
        n += 3 * c
            .districts
            .iter()
            .filter_map(|id| g.districts.get(*id))
            .filter(|d| {
                crate::production::district_operational(d)
                    && family(r, d.kind) == DistrictKind::IndustrialZone
            })
            .count() as i32;
        n -= 2 * c
            .territory
            .iter()
            .filter(|id| {
                g.board.get(**id).is_some_and(|t| {
                    t.improvement
                        .as_ref()
                        .is_some_and(|i| i.kind == ImprovementKind::Plantation && !i.pillaged)
                })
            })
            .count() as i32;
    }
    let isibongo = has(r, p, Trait::Isibongo);
    let fall_babylon = c.occupied && has(r, p, Trait::FallBabylon);
    let garrison = (isibongo || fall_babylon)
        && g.units
            .units_at(c.plot)
            .any(|(_, u)| u.owner == c.owner && r.units.get(u.kind).is_some_and(|d| d.melee > 0));
    if isibongo && garrison {
        n += if g
            .units
            .units_at(c.plot)
            .any(|(id, u)| u.owner == c.owner && crate::tactics::formation(g, id) > 1)
        {
            5
        } else {
            3
        };
    }
    if has(r, p, Trait::Toqui) && p.governors.iter().any(|gov| gov.city == Some(id)) {
        n += 4;
    }
    if fall_babylon && garrison {
        n += 5;
    }
    if has(r, p, Trait::RadioOranje) {
        n += 2 * g
            .trade_routes
            .iter()
            .filter(|(_, t)| {
                t.origin == id
                    && g.cities.get(t.destination).is_some_and(|c| {
                        c.owner
                            == p.capital
                                .and_then(|cap| g.cities.get(cap))
                                .map_or(c.owner, |c| c.owner)
                    })
            })
            .count() as i32;
    }
    n
}

pub fn guaranteed_loyalty(r: &Ruleset, g: &Game, id: CityId) -> bool {
    let Some(c) = g.cities.get(id) else {
        return false;
    };
    let Some(p) = g.players.get(c.owner) else {
        return false;
    };
    has(r, p, Trait::Bakuhan) && capital_distance(g, c.owner, c.plot).is_some_and(|d| d <= 6)
        || has(r, p, Trait::MediterraneanColonies)
            && c.founder == c.owner
            && coastal(g, c.plot)
            && same_home_continent(g, c.owner, c.plot)
}

pub fn envoy_multiplier(r: &Ruleset, g: &Game, actor: PlayerId, target: PlayerId) -> u32 {
    let Some(p) = g.players.get(actor) else {
        return 1;
    };
    let religious = if p.leader == Some(LeaderKind::Tamar) {
        let mut counts = BTreeMap::<ReligionId, usize>::new();
        for id in &p.cities {
            if let Some(religion) = g.cities.get(*id).and_then(crate::religion::majority) {
                *counts.entry(religion).or_default() += 1;
            }
        }
        counts
            .iter()
            .find(|(_, n)| **n * 2 > p.cities.len())
            .is_some_and(|(religion, _)| {
                g.players.get(target).is_some_and(|q| {
                    q.cities
                        .iter()
                        .filter_map(|id| g.cities.get(*id))
                        .filter_map(crate::religion::majority)
                        .any(|r| r == *religion)
                })
            })
    } else {
        false
    };
    let route = has(r, p, Trait::RoughRider)
        && g.trade_routes.iter().any(|(_, route)| {
            route.owner == actor
                && g.cities
                    .get(route.destination)
                    .is_some_and(|c| c.owner == target)
        });
    if religious || route { 2 } else { 1 }
}
pub fn levy_cost_percent(r: &Ruleset, g: &Game, actor: PlayerId) -> i32 {
    if owns(r, g, actor, Trait::VarangianGuard) {
        25
    } else if owns(r, g, actor, Trait::EpicQuest) {
        50
    } else {
        100
    }
}

pub fn alliance_common_war_experience(r: &Ruleset, g: &Game, a: PlayerId, b: PlayerId) -> u32 {
    if g.players
        .iter()
        .any(|(enemy, _)| super::super::enkidu::common_war(r, g, a, b, enemy))
    {
        50
    } else {
        0
    }
}

pub fn city_state_open_borders(g: &Game, actor: PlayerId) -> bool {
    identity(g, actor).is_some_and(|(_, l)| l == Some(LeaderKind::JoaoIii))
}

pub fn alliance_shares_visibility(g: &Game, a: PlayerId, b: PlayerId) -> bool {
    [a, b].into_iter().any(|actor| {
        identity(g, actor).is_some_and(|(_, leader)| leader == Some(LeaderKind::Poundmaker))
    })
}
