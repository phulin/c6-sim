//! Contextual civilization combat rules.
use super::*;

/// Flat strength contributed by civilization/leader conditions and unique unit abilities.
pub fn strength(
    r: &Ruleset,
    g: &Game,
    id: UnitId,
    opponent: Option<UnitId>,
    attacking: bool,
    target: PlotId,
) -> i32 {
    let Some(u) = g.units.get(id) else { return 0 };
    let Some(p) = g.players.get(u.owner) else {
        return 0;
    };
    let Some(def) = r.units.get(&u.kind) else {
        return 0;
    };
    let tile = g.board.get(target);
    let enemy = opponent.and_then(|id| g.units.get(id));
    let mut bonus = 0;
    if has(r, p, Trait::RoughRider) && same_home_continent(g, u.owner, target) {
        bonus += 5;
    }
    if attacking && has(r, p, Trait::GiftsTlatoani) {
        bonus += p
            .resources
            .iter()
            .filter(|(key, n)| {
                **n > 0
                    && r.resources
                        .get(*key)
                        .is_some_and(|d| d.class == ResourceClass::Luxury)
            })
            .count() as i32;
    }
    if attacking
        && has(r, p, Trait::Barbarossa)
        && enemy
            .and_then(|u| g.players.get(u.owner))
            .is_some_and(|p| p.kind == PlayerKind::CityState)
    {
        bonus += 7;
    }
    if has(r, p, Trait::Thermopylae) {
        bonus += p
            .policies
            .iter()
            .filter(|key| {
                r.policies
                    .get(*key)
                    .is_some_and(|d| d.slot == PolicySlot::Military)
            })
            .count() as i32;
    }
    if has(r, p, Trait::KingEburones)
        && matches!(
            def.class,
            UnitClass::Melee | UnitClass::AntiCavalry | UnitClass::Ranged
        )
    {
        bonus += 2 * g
            .units
            .iter()
            .filter(|(other, v)| {
                *other != id
                    && g.board.distance(u.plot, v.plot) == Some(1)
                    && r.units.get(&v.kind).is_some_and(|d| {
                        matches!(
                            d.class,
                            UnitClass::Melee | UnitClass::AntiCavalry | UnitClass::Ranged
                        )
                    })
            })
            .count() as i32;
    }
    if has(r, p, Trait::CouncilMinisters) && tile.is_some_and(|p| p.hills) {
        bonus += 4;
    }
    if has(r, p, Trait::DivineWind)
        && (def.domain == Domain::Land && coastal(g, u.plot)
            || def.domain == Domain::Sea
                && g.board
                    .get(u.plot)
                    .is_some_and(|p| p.terrain == Terrain::Coast))
    {
        bonus += 5;
    }
    if has(r, p, Trait::IxMutalAjaw) && capital_distance(g, u.owner, u.plot).is_some_and(|d| d <= 6)
    {
        bonus += 5;
    }
    if has(r, p, Trait::SwiftHawk)
        && enemy
            .and_then(|u| g.players.get(u.owner))
            .is_some_and(|p| p.kind == PlayerKind::FreeCities)
    {
        bonus += 10;
    }
    if has(r, p, Trait::SwiftHawk) && enemy.is_some_and(|e| golden(g, e.owner)) {
        bonus += 10;
    }
    if has(r, p, Trait::Magnificent)
        && !golden(g, u.owner)
        && enemy.is_some_and(|e| !golden(g, e.owner))
    {
        bonus += 4;
    }
    if attacking && has(r, p, Trait::KillerCyrus) && enemy.is_some_and(|e| e.hp < 100) {
        bonus += 5;
    }
    if attacking && has(r, p, Trait::SwordPersia) && enemy.is_some_and(|e| e.hp == 100) {
        bonus += 5;
    }
    if has(r, p, Trait::DriveAggressors)
        && g.board.get(u.plot).is_some_and(|t| {
            matches!(
                t.feature,
                Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
            )
        })
    {
        bonus += if g
            .board
            .get(u.plot)
            .is_some_and(|t| t.owner == Some(u.owner))
        {
            10
        } else {
            5
        };
    }
    if has(r, p, Trait::ElEscorial)
        && p.religion.is_some()
        && enemy
            .and_then(|e| g.players.get(e.owner))
            .is_some_and(|e| e.religion != p.religion)
    {
        bonus += 5;
    }
    if has(r, p, Trait::GreatTurkishBombard)
        && attacking
        && def.class == UnitClass::Siege
        && tile.is_some_and(|t| t.city.is_some() || t.district.is_some())
    {
        bonus += 5;
    }
    if has(r, p, Trait::Taxis)
        && let Some(religion) = p.religion
    {
        bonus += 3 * g
            .world
            .religions
            .iter()
            .filter(|(_, r)| {
                r.holy_city
                    .and_then(|id| g.cities.get(id))
                    .is_some_and(|c| crate::religion::majority(c) == Some(religion))
            })
            .count() as i32;
    }
    if let Some(s) = g.systems.civilization.players.get(&u.owner)
        && s.combat_until > g.turn
    {
        bonus += 5;
    }
    if g.systems
        .civilization
        .units
        .get(&id)
        .is_some_and(|s| s.emancipation)
    {
        bonus += 5;
    }
    let adjacent = g.board.neighbors(u.plot);
    match u.kind.as_str() {
        "gaesatae" => {
            if enemy
                .and_then(|e| r.units.get(&e.kind))
                .is_some_and(|d| d.melee > def.melee)
            {
                bonus += 10;
            }
            if tile.is_some_and(|t| t.district.is_some()) {
                bonus += 5;
            }
        }
        "hoplite" => {
            if g.units.iter().any(|(other, v)| {
                other != id
                    && v.owner == u.owner
                    && v.kind == "hoplite"
                    && adjacent.contains(&v.plot)
            }) {
                bonus += 10;
            }
        }
        "rough_rider" => {
            if g.board.get(u.plot).is_some_and(|t| t.hills) {
                bonus += 10;
            }
        }
        "redcoat" => {
            if !same_home_continent(g, u.owner, u.plot) {
                bonus += 10;
            }
        }
        "berserker" => bonus += if attacking { 10 } else { -5 },
        "malon_raider" => {
            if g.board
                .get(u.plot)
                .is_some_and(|t| t.owner == Some(u.owner))
                || adjacent
                    .iter()
                    .any(|id| g.board.get(*id).is_some_and(|t| t.owner == Some(u.owner)))
            {
                bonus += 5;
            }
        }
        "p51_mustang" => {
            if enemy
                .and_then(|e| r.units.get(&e.kind))
                .is_some_and(|d| d.class == UnitClass::AirFighter)
            {
                bonus += 5;
            }
        }
        "digger" => {
            if g.board
                .get(u.plot)
                .is_some_and(|t| t.terrain == Terrain::Coast)
            {
                bonus += 10;
            }
            if tile.is_some_and(|t| t.owner.is_some_and(|o| o != u.owner)) {
                bonus += 5;
            }
        }
        "garde_imperiale" => {
            if same_home_continent(g, u.owner, u.plot) {
                bonus += 10;
            }
        }
        "hetairoi" => {
            if g.units.iter().any(|(_, v)| {
                v.owner == u.owner
                    && v.kind == "great_general"
                    && g.board.distance(u.plot, v.plot).is_some_and(|d| d <= 2)
            }) {
                bonus += 5;
            }
        }
        "black_army" => {
            bonus += 3 * g
                .units
                .iter()
                .filter(|(id, v)| {
                    v.owner == u.owner
                        && adjacent.contains(&v.plot)
                        && crate::diplomacy::is_levied_unit(g, *id)
                })
                .count() as i32;
        }
        "huszar" => {
            bonus += 3 * p
                .met
                .iter()
                .filter(|other| {
                    g.diplomacy
                        .relation(u.owner, **other)
                        .is_some_and(|r| r.alliance)
                })
                .count() as i32;
        }
        "crouching_tiger" => {
            if g.board.distance(u.plot, target) == Some(1) {
                bonus += 10;
            }
        }
        _ => {}
    }
    // Varu penalties apply once, even if several elephants are adjacent.
    if g.units.iter().any(|(_, v)| {
        v.owner != u.owner
            && v.kind == "varu"
            && adjacent.contains(&v.plot)
            && crate::systems::is_at_war(g, v.owner, u.owner)
    }) {
        bonus -= 5;
    }
    if g.units.iter().any(|(_, v)| {
        v.owner == u.owner
            && v.kind == "tagma"
            && v.plot != u.plot
            && g.board.distance(u.plot, v.plot).is_some_and(|d| d <= 1)
    }) {
        bonus += 4;
    }
    if u.kind == "llanero" {
        bonus += 2 * g
            .units
            .iter()
            .filter(|(other, v)| {
                *other != id
                    && v.owner == u.owner
                    && v.kind == "llanero"
                    && adjacent.contains(&v.plot)
            })
            .count() as i32;
    }
    bonus
}

pub fn heal_on_kill(r: &Ruleset, g: &Game, id: UnitId) -> i32 {
    g.units
        .get(id)
        .filter(|u| owns(r, g, u.owner, Trait::KillerCyrus))
        .map_or(0, |_| 30)
}

pub fn experience_percent(r: &Ruleset, g: &Game, id: UnitId) -> i32 {
    let Some(u) = g.units.get(id) else { return 0 };
    let Some(d) = r.units.get(&u.kind) else {
        return 0;
    };
    i32::from(owns(r, g, u.owner, Trait::TaSeti) && d.class == UnitClass::Ranged) * 50
        + i32::from(u.kind == "p51_mustang") * 50
        + g.systems
            .civilization
            .units
            .get(&id)
            .map(|s| s.experience_percent)
            .unwrap_or(0)
}

pub fn movement_bonus(r: &Ruleset, g: &Game, id: UnitId) -> i32 {
    let Some(u) = g.units.get(id) else { return 0 };
    let mut n = 0;
    if u.embarked && (owns(r,g,u.owner,Trait::Mana)||u.kind=="settler"&&owns(r,g,u.owner,Trait::MediterraneanColonies)){n+=2;}
    if g.systems
        .civilization
        .players
        .get(&u.owner)
        .is_some_and(|s| s.movement_until > g.turn)
    {
        n += 2;
    }
    if owns(r, g, u.owner, Trait::DriveAggressors)
        && g.board.get(u.plot).is_some_and(|t| {
            matches!(
                t.feature,
                Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
            )
        })
    {
        n += if g
            .board
            .get(u.plot)
            .is_some_and(|t| t.owner == Some(u.owner))
        {
            2
        } else {
            1
        };
    }
    n
}

pub fn can_enter_ocean(r: &Ruleset, g: &Game, id: UnitId) -> bool {
    let Some(u) = g.units.get(id) else {
        return false;
    };
    let Some(p) = g.players.get(u.owner) else {
        return false;
    };
    has(r, p, Trait::Mana) || has(r, p, Trait::Knarr) && p.technologies.contains("shipbuilding")
}

pub fn can_embark(r: &Ruleset, g: &Game, id: UnitId) -> bool {
    let Some(u) = g.units.get(id) else {
        return false;
    };
    let Some(p) = g.players.get(u.owner) else {
        return false;
    };
    has(r, p, Trait::Mana)
        || has(r, p, Trait::CasaIndia) && r.units.get(&u.kind).is_some_and(|d| d.can_trade)
}

pub fn embark_movement_cost(r: &Ruleset, g: &Game, id: UnitId) -> Option<i32> {
    let u = g.units.get(id)?;
    let p = g.players.get(u.owner)?;
    (has(r, p, Trait::Knarr)
        || has(r, p, Trait::MediterraneanColonies) && u.kind == "settler"
        || has(r, p, Trait::ExaltedGoddess)
            && r.units
                .get(&u.kind)
                .is_some_and(|d| d.class == UnitClass::Religious))
    .then_some(1)
}

pub fn sight_bonus(r: &Ruleset, g: &Game, id: UnitId) -> u32 {
    let Some(u) = g.units.get(id) else { return 0 };
    let Some(p) = g.players.get(u.owner) else {
        return 0;
    };
    u32::from(has(r, p, Trait::PortaCerco))
        + 2 * u32::from(
            has(r, p, Trait::MediterraneanColonies) && u.kind == "settler" && u.embarked,
        )
}

pub fn flanking_multiplier(r: &Ruleset, g: &Game, id: UnitId) -> i32 {
    if g.units
        .get(id)
        .is_some_and(|u| owns(r, g, u.owner, Trait::Victorious))
    {
        2
    } else {
        1
    }
}

pub fn full_city_damage(r: &Ruleset, g: &Game, id: UnitId, city: CityId) -> bool {
    let Some(u) = g.units.get(id) else {
        return false;
    };
    let Some(p) = g.players.get(u.owner) else {
        return false;
    };
    has(r, p, Trait::Porphyrogennetos)
        && r.units
            .get(&u.kind)
            .is_some_and(|d| matches!(d.class, UnitClass::LightCavalry | UnitClass::HeavyCavalry))
        && p.religion.is_some()
        && g.cities
            .get(city)
            .is_some_and(|c| crate::religion::majority(c) == p.religion)
}

pub fn can_coastal_raid(r: &Ruleset, g: &Game, id: UnitId) -> bool {
    let Some(u) = g.units.get(id) else {
        return false;
    };
    let Some(d) = r.units.get(&u.kind) else {
        return false;
    };
    d.class == UnitClass::NavalRaider
        || d.class == UnitClass::NavalMelee && owns(r, g, u.owner, Trait::ThunderboltNorth)
}

pub fn on_pillage(r: &Ruleset, g: &mut Game, id: UnitId, _plot: PlotId, kind: &str) {
    let Some(u) = g.units.get(id) else { return };
    let actor = u.owner;
    if owns(r, g, actor, Trait::ThunderboltNorth) {
        let amount = 2500 + g.players.get(actor).unwrap().era as i32 * 500;
        let bonus = match kind {
            "mine" => Yields {
                science: amount,
                ..Yields::ZERO
            },
            "quarry" | "pasture" | "plantation" | "camp" => Yields {
                culture: amount,
                ..Yields::ZERO
            },
            _ => Yields::ZERO,
        };
        reward(g, actor, bonus);
    }
}

pub fn pillage_movement_cost(g: &Game, id: UnitId) -> Option<i32> {
    g.units
        .get(id)
        .filter(|u| u.kind == "malon_raider")
        .map(|_| 1)
}

pub fn heals_neutral_sea(r: &Ruleset, g: &Game, id: UnitId) -> bool {
    g.units.get(id).is_some_and(|u| {
        owns(r, g, u.owner, Trait::Knarr)
            && r.units
                .get(&u.kind)
                .is_some_and(|d| d.class == UnitClass::NavalMelee)
    })
}

pub fn religious_strength_bonus(
    r: &Ruleset,
    g: &Game,
    u: &Unit,
    opponent: Option<PlayerId>,
) -> i32 {
    let Some(p) = g.players.get(u.owner) else {
        return 0;
    };
    let mut n = 0;
    if has(r, p, Trait::Taxis)
        && let Some(religion) = p.religion
    {
        n += 3 * g
            .world
            .religions
            .iter()
            .filter(|(_, r)| {
                r.holy_city
                    .and_then(|id| g.cities.get(id))
                    .is_some_and(|c| crate::religion::majority(c) == Some(religion))
            })
            .count() as i32;
    }
    if has(r, p, Trait::ElEscorial)
        && let Some(other) = opponent.and_then(|id| g.players.get(id))
        && p.religion.is_some()
        && other.religion != p.religion
    {
        n += 5;
    }
    n
}

pub fn formation_civic(r: &Ruleset, p: &Player, naval: bool, size: u8) -> &'static str {
    if naval && has(r, p, Trait::TreasureFleet) {
        "mercantilism"
    } else if !naval && has(r, p, Trait::Amabutho) {
        if size >= 3 {
            "nationalism"
        } else {
            "mercenaries"
        }
    } else if size >= 3 {
        "mobilization"
    } else {
        "nationalism"
    }
}
pub fn formation_strength_bonus(r: &Ruleset, p: &Player, size: u8) -> i32 {
    i32::from(size > 1 && has(r, p, Trait::Amabutho)) * 5
}
pub fn promotion_ends_movement(r: &Ruleset, p: &Player) -> bool {
    !has(r, p, Trait::EjercitoPatriota)
}
pub fn free_promotion_count(g: &Game, id: UnitId) -> u32 {
    g.systems
        .civilization
        .units
        .get(&id)
        .map_or(0, |s| s.free_promotions)
}
pub fn promotion_used(g: &mut Game, id: UnitId) {
    if let Some(s) = g.systems.civilization.units.get_mut(&id) {
        s.free_promotions = s.free_promotions.saturating_sub(1);
    }
}
pub fn unit_resource_exempt(g: &Game, id: UnitId) -> bool {
    g.systems
        .civilization
        .units
        .get(&id)
        .is_some_and(|s| s.resource_exempt)
}
