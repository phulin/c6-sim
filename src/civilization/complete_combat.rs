//! Contextual civilization combat rules.
use super::*;
use crate::civilization::traits::trait_check;
use crate::model::ImprovementKind;
use crate::research::membership::CivicId;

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
    let Some(def) = r.units.get(u.kind) else {
        return 0;
    };
    let religious_support = def
        .religious_support_strength
        .filter(|effect| {
            g.units.iter().any(|(other, source)| {
                other != id
                    && source.owner == u.owner
                    && source.hp > 0
                    && g.board
                        .distance(u.plot, source.plot)
                        .is_some_and(|d| d <= effect.range)
                    && r.units
                        .get(source.kind)
                        .is_some_and(|d| d.class == UnitClass::Religious)
            })
        })
        .map_or(0, |effect| effect.strength);
    let battle = if attacking { target } else { u.plot };
    let tile = g.board.get(battle);
    let enemy = opponent.and_then(|id| g.units.get(id));
    let mut bonus = religious_support
        + general_aura(r, g, id)
        + g.systems.civilization.units.get(&id).map_or(0, |s| {
            s.permanent_strength
                + if attacking && tile.is_some_and(|t| t.district.is_some()) {
                    s.district_strength
                } else {
                    0
                }
        });
    if has(r, p, Trait::RoughRider) && same_home_continent(g, u.owner, battle) {
        bonus += 5;
    }
    if attacking && has(r, p, Trait::GiftsTlatoani) {
        bonus += crate::resources::connected_luxuries(r, g, u.owner).len() as i32;
    }
    if attacking
        && has(r, p, Trait::Barbarossa)
        && enemy
            .map(|u| u.owner)
            .or_else(|| tile.and_then(|t| t.owner))
            .and_then(|owner| g.players.get(owner))
            .is_some_and(|p| p.kind == PlayerKind::CityState)
    {
        bonus += 7;
    }
    if has(r, p, Trait::Thermopylae) {
        bonus += crate::ordinary_content::active_policy_keys(r, g, u.owner)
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
                    && r.units.get(v.kind).is_some_and(|d| d.melee > 0)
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
        && different_empire_faiths(
            g,
            u.owner,
            enemy.map(|e| e.owner).or_else(|| {
                tile.filter(|_| attacking)
                    .and_then(|t| t.city)
                    .and_then(|city| g.cities.get(city))
                    .map(|c| c.owner)
            }),
        )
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
    if crate::tactics::active_escort(r, g, id).is_some() {
        bonus += def.escort_strength;
    }
    let adjacent = g.board.neighbors(u.plot);
    match u.kind {
        UnitKind::SabumKibittum => {
            if enemy.and_then(|v| r.units.get(v.kind)).is_some_and(|d| {
                matches!(d.class, UnitClass::LightCavalry | UnitClass::HeavyCavalry)
            }) {
                bonus += 17;
            }
        }
        UnitKind::Dromon => {
            if opponent.is_some() {
                bonus += 10;
            }
        }
        UnitKind::Hulche => {
            if attacking && enemy.is_some_and(|v| v.hp < 100) {
                bonus += 5;
            }
        }
        UnitKind::Khevsur => {
            if tile.is_some_and(|t| t.hills) {
                bonus += 7;
            }
        }
        UnitKind::Highlander => {
            if tile.is_some_and(|t| t.hills || t.feature == Some(Feature::Woods)) {
                bonus += 5;
            }
        }
        UnitKind::Cossack => {
            if g.board
                .get(battle)
                .is_some_and(|t| t.owner == Some(u.owner))
                || g.board
                    .neighbors(battle)
                    .iter()
                    .any(|id| g.board.get(*id).is_some_and(|t| t.owner == Some(u.owner)))
            {
                bonus += 5;
            }
        }
        UnitKind::Carolean => bonus += u.movement.scaled_whole(3),
        UnitKind::Hypaspist => {
            if attacking && tile.is_some_and(|t| t.district.is_some()) {
                bonus += 5;
            }
        }
        UnitKind::DeZevenProvincien => {
            if attacking && tile.is_some_and(|t| t.district.is_some()) {
                bonus += 7;
            }
        }
        UnitKind::Mountie => {
            let parks: Vec<_> = g
                .systems
                .culture
                .parks
                .iter()
                .filter(|park| {
                    park.plots
                        .iter()
                        .any(|id| g.board.distance(battle, *id).is_some_and(|d| d <= 2))
                })
                .collect();
            if !parks.is_empty() {
                bonus += 5;
            }
            if parks
                .iter()
                .any(|park| g.cities.get(park.city).is_some_and(|c| c.owner == u.owner))
            {
                bonus += 5;
            }
        }
        UnitKind::Gaesatae => {
            if enemy
                .and_then(|e| r.units.get(e.kind))
                .is_some_and(|d| d.melee > def.melee)
            {
                bonus += 10;
            }
            if tile.is_some_and(|t| t.district.is_some()) {
                bonus += 5;
            }
        }
        UnitKind::Hoplite => {
            if g.units.iter().any(|(other, v)| {
                other != id
                    && v.owner == u.owner
                    && v.kind == UnitKind::Hoplite
                    && adjacent.contains(&v.plot)
            }) {
                bonus += 10;
            }
        }
        UnitKind::RoughRider => {
            if tile.is_some_and(|t| t.hills) {
                bonus += 10;
            }
        }
        UnitKind::Redcoat => {
            if !same_home_continent(g, u.owner, u.plot) {
                bonus += 10;
            }
        }
        UnitKind::Berserker => {
            if attacking {
                bonus += 10;
            } else if enemy
                .and_then(|v| r.units.get(v.kind))
                .is_some_and(|d| d.ranged == 0 && d.bombard == 0)
            {
                bonus -= 5;
            }
        }
        UnitKind::MalonRaider => {
            if g.board.ids().any(|id| {
                g.board.get(id).is_some_and(|t| t.owner == Some(u.owner))
                    && g.board.distance(id, battle).is_some_and(|d| d <= 4)
            }) {
                bonus += 5;
            }
        }
        UnitKind::P51Mustang => {
            if enemy
                .and_then(|e| r.units.get(e.kind))
                .is_some_and(|d| d.class == UnitClass::AirFighter)
            {
                bonus += 5;
            }
        }
        UnitKind::Digger => {
            if coastal(g, battle) {
                bonus += 10;
            }
            if tile.is_some_and(|t| t.owner != Some(u.owner)) {
                bonus += 5;
            }
        }
        UnitKind::GardeImperiale => {
            if same_home_continent(g, u.owner, u.plot) {
                bonus += 10;
            }
        }
        UnitKind::Hetairoi => {
            if g.units.iter().any(|(_, v)| {
                v.owner == u.owner
                    && v.kind == UnitKind::GreatGeneral
                    && g.board.distance(u.plot, v.plot).is_some_and(|d| d <= 2)
            }) {
                bonus += 5;
            }
        }
        UnitKind::BlackArmy => {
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
        UnitKind::Huszar => {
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
        _ => {}
    }
    // Varu penalties apply once, even if several elephants are adjacent.
    if g.units.iter().any(|(_, v)| {
        v.owner != u.owner
            && v.kind == UnitKind::Varu
            && adjacent.contains(&v.plot)
            && crate::systems::is_at_war(g, v.owner, u.owner)
    }) {
        bonus -= 5;
    }
    if g.units.iter().any(|(_, v)| {
        v.owner != u.owner
            && v.kind == UnitKind::Toa
            && adjacent.contains(&v.plot)
            && crate::systems::is_at_war(g, v.owner, u.owner)
    }) {
        bonus -= 5;
    }
    bonus += crate::unit_auras::strength_bonus(r, g, id, crate::unit_auras::Strength::Combat);
    if u.kind == UnitKind::Llanero {
        bonus += 2 * g
            .units
            .iter()
            .filter(|(other, v)| {
                *other != id
                    && v.owner == u.owner
                    && v.kind == UnitKind::Llanero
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
    let Some(d) = r.units.get(u.kind) else {
        return 0;
    };
    i32::from(owns(r, g, u.owner, Trait::TaSeti) && d.class == UnitClass::Ranged) * 50
        + i32::from(u.kind == UnitKind::P51Mustang) * 50
        + i32::from(u.kind == UnitKind::Impi) * 25
}

pub fn movement_bonus(r: &Ruleset, g: &Game, id: UnitId) -> i32 {
    g.units.get(id).map_or(0, |unit| {
        movement_bonus_for(r, g, unit, g.board.get(unit.plot))
    })
}

pub(crate) fn movement_bonus_for(r: &Ruleset, g: &Game, u: &Unit, tile: Option<&Plot>) -> i32 {
    let mut n = owner_movement_bonus(g, u.owner);
    if u.embarked
        && (owns(r, g, u.owner, Trait::Mana)
            || u.kind == UnitKind::Settler && owns(r, g, u.owner, Trait::MediterraneanColonies))
    {
        n += 2;
    }
    if owns(r, g, u.owner, Trait::DriveAggressors)
        && tile.is_some_and(|t| {
            matches!(
                t.feature,
                Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
            )
        })
    {
        n += if tile.is_some_and(|t| t.owner == Some(u.owner)) {
            2
        } else {
            1
        };
    }
    n
}

pub(crate) fn owner_movement_bonus(g: &Game, owner: PlayerId) -> i32 {
    2 * i32::from(
        g.systems
            .civilization
            .players
            .get(&owner)
            .is_some_and(|s| s.movement_until > g.turn),
    )
}

pub fn can_enter_ocean(r: &Ruleset, g: &Game, id: UnitId) -> bool {
    let Some(u) = g.units.get(id) else {
        return false;
    };
    let Some(p) = g.players.get(u.owner) else {
        return false;
    };
    can_enter_ocean_for_player(r, p)
}

pub(crate) fn can_enter_ocean_for_player(r: &Ruleset, p: &Player) -> bool {
    let has = trait_check(r, p);
    has(Trait::Mana)
        || has(Trait::Knarr)
            && p.technologies
                .contains(&crate::research::membership::TechnologyId::Shipbuilding)
}

pub fn can_embark(r: &Ruleset, g: &Game, id: UnitId) -> bool {
    let Some(u) = g.units.get(id) else {
        return false;
    };
    let Some(p) = g.players.get(u.owner) else {
        return false;
    };
    can_embark_for_player(r, p, r.units.get(u.kind).is_some_and(|d| d.can_trade))
}

pub(crate) fn can_embark_for_player(r: &Ruleset, p: &Player, trader: bool) -> bool {
    let has = trait_check(r, p);
    has(Trait::Mana) || has(Trait::CasaIndia) && trader
}

pub fn embark_movement_cost(r: &Ruleset, g: &Game, id: UnitId) -> Option<i32> {
    let u = g.units.get(id)?;
    let p = g.players.get(u.owner)?;
    if has(r, p, Trait::ExaltedGoddess)
        && r.units
            .get(u.kind)
            .is_some_and(|d| d.class == UnitClass::Religious)
    {
        return Some(0);
    }
    (has(r, p, Trait::Knarr)
        || has(r, p, Trait::MediterraneanColonies) && u.kind == UnitKind::Settler)
        .then_some(1)
}

pub fn sight_bonus(r: &Ruleset, g: &Game, id: UnitId) -> u32 {
    g.units
        .get(id)
        .map_or(0, |unit| sight_bonus_for(r, g, unit, unit.embarked))
}

pub(crate) fn sight_bonus_for(r: &Ruleset, g: &Game, unit: &Unit, embarked: bool) -> u32 {
    let Some(player) = g.players.get(unit.owner) else {
        return 0;
    };
    CivilizationSight::new(r, player).bonus(unit, embarked)
}

/// Civilization and leader sight bonuses shared by all units of a player.
#[derive(Clone, Copy, Default)]
pub(crate) struct CivilizationSight {
    all_units: bool,
    embarked_settlers: bool,
}

impl CivilizationSight {
    pub(crate) fn new(rules: &Ruleset, player: &Player) -> Self {
        let mut sight = Self::default();
        for ability in crate::civilization::abilities(rules, player) {
            match ability {
                Ability::Rule(Trait::PortaCerco) => sight.all_units = true,
                Ability::Rule(Trait::MediterraneanColonies) => sight.embarked_settlers = true,
                _ => {}
            }
        }
        sight
    }

    pub(crate) fn bonus(self, unit: &Unit, embarked: bool) -> u32 {
        u32::from(self.all_units)
            + 2 * u32::from(self.embarked_settlers && embarked && unit.kind == UnitKind::Settler)
    }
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

/// Basil's land cavalry use normal wall and city HP damage against a matching majority.
pub fn full_city_damage(r: &Ruleset, g: &Game, id: UnitId, city: CityId) -> bool {
    let Some(u) = g.units.get(id) else {
        return false;
    };
    let Some(p) = g.players.get(u.owner) else {
        return false;
    };
    has(r, p, Trait::Porphyrogennetos)
        && r.units.get(u.kind).is_some_and(|d| {
            d.domain == Domain::Land
                && matches!(d.class, UnitClass::LightCavalry | UnitClass::HeavyCavalry)
        })
        && p.religion.is_some()
        && g.cities
            .get(city)
            .is_some_and(|c| crate::religion::majority(c) == p.religion)
}

pub fn can_coastal_raid(r: &Ruleset, g: &Game, id: UnitId) -> bool {
    let Some(u) = g.units.get(id) else {
        return false;
    };
    let Some(d) = r.units.get(u.kind) else {
        return false;
    };
    d.class == UnitClass::NavalRaider
        || d.class == UnitClass::NavalMelee && owns(r, g, u.owner, Trait::ThunderboltNorth)
}

pub fn pillage_bonus(r: &Ruleset, g: &Game, id: UnitId, kind: ImprovementKind) -> Yields {
    let Some(u) = g.units.get(id) else {
        return Yields::ZERO;
    };
    let actor = u.owner;
    if owns(r, g, actor, Trait::ThunderboltNorth) {
        let amount = crate::tactics::scaled_pillage_amount(r, g, actor, 25);
        let bonus = match kind {
            ImprovementKind::Mine => Yields {
                science: amount,
                ..Yields::ZERO
            },
            ImprovementKind::Quarry
            | ImprovementKind::Pasture
            | ImprovementKind::Plantation
            | ImprovementKind::Camp => Yields {
                culture: amount,
                ..Yields::ZERO
            },
            _ => Yields::ZERO,
        };
        return bonus;
    }
    Yields::ZERO
}

pub fn pillage_movement_cost(g: &Game, id: UnitId) -> Option<i32> {
    g.units
        .get(id)
        .filter(|u| u.kind == UnitKind::MalonRaider)
        .map(|_| 1)
}

pub fn heals_neutral_sea(r: &Ruleset, g: &Game, id: UnitId) -> bool {
    g.units.get(id).is_some_and(|u| {
        owns(r, g, u.owner, Trait::Knarr)
            && r.units
                .get(u.kind)
                .is_some_and(|d| d.class == UnitClass::NavalMelee)
    })
}

// El Escorial compares civilizations' current majority faiths. Neither a unit's
// carried faith, its owner's founded faith, nor the battle city's faith selects it.
fn different_empire_faiths(g: &Game, owner: PlayerId, opponent: Option<PlayerId>) -> bool {
    let Some(own) = crate::religion::empire_majority(g, owner) else {
        return false;
    };
    opponent
        .and_then(|other| crate::religion::empire_majority(g, other))
        .is_some_and(|other| other != own)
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
    if has(r, p, Trait::ElEscorial) && different_empire_faiths(g, u.owner, opponent) {
        n += 5;
    }
    n
}

pub fn formation_civic(r: &Ruleset, p: &Player, naval: bool, size: u8) -> CivicId {
    if naval && has(r, p, Trait::TreasureFleet) {
        CivicId::Mercantilism
    } else if !naval && has(r, p, Trait::Amabutho) {
        if size >= 3 {
            CivicId::Nationalism
        } else {
            CivicId::Mercenaries
        }
    } else if size >= 3 {
        CivicId::Mobilization
    } else {
        CivicId::Nationalism
    }
}
pub fn formation_strength_bonus(r: &Ruleset, p: &Player, size: u8) -> i32 {
    i32::from(size > 1 && has(r, p, Trait::Amabutho)) * 5
}
pub fn promotion_ends_movement(r: &Ruleset, p: &Player) -> bool {
    !has(r, p, Trait::EjercitoPatriota)
}
pub fn unit_resource_exempt(g: &Game, id: UnitId) -> bool {
    g.systems
        .civilization
        .units
        .get(&id)
        .is_some_and(|s| s.resource_exempt)
}

pub fn extra_attacks(g: &Game, id: UnitId) -> u32 {
    u32::from(g.units.get(id).is_some_and(|u| u.kind == UnitKind::Warakaq))
}
pub fn ignores_wound_penalty(g: &Game, id: UnitId) -> bool {
    g.units.get(id).is_some_and(|u| u.kind == UnitKind::Samurai)
}
pub fn unique_moves_after_attacking(g: &Game, id: UnitId) -> bool {
    g.units
        .get(id)
        .is_some_and(|u| matches!(u.kind, UnitKind::Cossack | UnitKind::VoiChien))
}
pub fn unique_heals_after_acting(g: &Game, id: UnitId) -> bool {
    g.units.get(id).is_some_and(|u| u.kind == UnitKind::Mamluk)
}
pub fn support_percent(r: &Ruleset, g: &Game, id: UnitId) -> i32 {
    let unique = g.units.get(id).map_or(100, |u| {
        if u.kind == UnitKind::Hypaspist {
            150
        } else {
            100
        }
    });
    unique * flanking_multiplier(r, g, id)
}
pub fn unique_terrain_cost(g: &Game, id: UnitId, to: PlotId) -> Option<i32> {
    crate::query::movement::unique_terrain_discount(g.units.get(id)?, g.board.get(to)?).then_some(1)
}
pub fn trader_protected(r: &Ruleset, g: &Game, id: UnitId) -> bool {
    let Some(u) = g.units.get(id) else {
        return false;
    };
    let Some(d) = r.units.get(u.kind) else {
        return false;
    };
    if !d.can_trade {
        return false;
    }
    let water = g.board.get(u.plot).is_some_and(crate::query::is_water);
    trader_guarded(g, u, water)
}

pub(crate) fn trader_guarded(g: &Game, trader: &Unit, water: bool) -> bool {
    let guard = if water {
        UnitKind::Bireme
    } else {
        UnitKind::MandekaluCavalry
    };
    g.units.iter().any(|(_, v)| {
        v.owner == trader.owner
            && v.kind == guard
            && v.hp > 0
            && g.board
                .distance(trader.plot, v.plot)
                .is_some_and(|d| d <= 4)
    })
}

pub fn player_flanking_multiplier(r: &Ruleset, g: &Game, actor: PlayerId) -> i32 {
    if owns(r, g, actor, Trait::Victorious) {
        2
    } else {
        1
    }
}
pub fn maintenance_discount(r: &Ruleset, p: &Player) -> i32 {
    if has(r, p, Trait::VarangianGuard) {
        200
    } else {
        0
    }
}
pub fn full_barbarian_experience(r: &Ruleset, g: &Game, actor: PlayerId) -> bool {
    owns(r, g, actor, Trait::VeniVidiVici)
}
pub fn unique_healing_bonus(g: &Game, id: UnitId) -> i32 {
    g.units
        .get(id)
        .and_then(|u| g.board.get(u.plot))
        .and_then(|p| p.improvement.as_ref())
        .filter(|i| i.kind == ImprovementKind::Pa && !i.pillaged)
        .map_or(0, |_| 10)
}
pub fn merge_unit_effects(
    g: &mut Game,
    survivor: UnitId,
    consumed: UnitId,
    keep_source_experience: bool,
) {
    if keep_source_experience
        && let Some(percent) = g.units.get(consumed).map(|u| u.training_experience_percent)
        && let Some(unit) = g.units.get_mut(survivor)
    {
        unit.training_experience_percent = percent;
    }
    if let Some(source) = g.systems.civilization.units.remove(&consumed) {
        let dest = g.systems.civilization.units.entry(survivor).or_default();
        dest.emancipation |= source.emancipation;
        dest.resource_exempt |= source.resource_exempt;
        dest.permanent_strength = dest.permanent_strength.max(source.permanent_strength);
        dest.district_strength = dest.district_strength.max(source.district_strength);
    }
}
