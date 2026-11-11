//! The ten public Civilopedia Comandante identities and externally selected retirement targets.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Comandante {
    AntonioPaez,
    AntonioJoseDeSucre,
    GregorMacGregor,
    SantiagoMarino,
    MarianoMontilla,
    AntonioNarino,
    FranciscoPaulaSantander,
    ManuelPiar,
    JoseFelixRibas,
    RafaelUrdaneta,
}
impl Comandante {
    pub const ALL: [Self; 10] = [
        Self::AntonioPaez,
        Self::AntonioJoseDeSucre,
        Self::GregorMacGregor,
        Self::SantiagoMarino,
        Self::MarianoMontilla,
        Self::AntonioNarino,
        Self::FranciscoPaulaSantander,
        Self::ManuelPiar,
        Self::JoseFelixRibas,
        Self::RafaelUrdaneta,
    ];
    pub fn needs_target(self) -> bool {
        matches!(self, Self::GregorMacGregor | Self::ManuelPiar)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct General {
    pub identity: Comandante,
    pub era: Era,
}
pub fn grant_general(r: &Ruleset, g: &mut Game, actor: PlayerId, era: Era) {
    let Some(plot) = g
        .players
        .get(actor)
        .and_then(|p| p.capital)
        .and_then(|id| g.cities.get(id))
        .map(|c| c.plot)
    else {
        return;
    };
    let available: Vec<_> = Comandante::ALL
        .into_iter()
        .filter(|kind| !g.systems.civilization.generals_earned.contains(kind))
        .collect();
    let Some(index) = g.rng.gameplay.below(available.len() as u32) else {
        return;
    };
    let identity = available[index as usize];
    if let Some(id) = spawn(r, g, actor, "comandante_general", plot) {
        g.systems
            .civilization
            .generals
            .insert(id, General { identity, era });
        g.systems.civilization.generals_earned.insert(identity);
    }
}
pub fn general_aura(r: &Ruleset, g: &Game, id: UnitId) -> i32 {
    let Some(u) = g.units.get(id) else { return 0 };
    if r.units
        .get(&u.kind)
        .is_none_or(|d| d.domain != Domain::Land || !military(d))
    {
        return 0;
    }
    if g.systems
        .civilization
        .generals
        .keys()
        .filter_map(|id| g.units.get(*id))
        .any(|v| v.owner == u.owner && g.board.distance(v.plot, u.plot).is_some_and(|d| d <= 2))
    {
        5
    } else {
        0
    }
}
fn military(d: &UnitDef) -> bool {
    d.melee > 0
        && !matches!(
            d.class,
            UnitClass::Religious | UnitClass::Civilian | UnitClass::Support
        )
}
pub fn validate_retirement(
    r: &Ruleset,
    g: &Game,
    actor: PlayerId,
    id: UnitId,
    target: Option<UnitId>,
) -> Result<(), String> {
    let u = g
        .units
        .get(id)
        .filter(|u| u.owner == actor && !u.movement.is_empty())
        .ok_or("Comandante not ready")?;
    let general = g
        .systems
        .civilization
        .generals
        .get(&id)
        .ok_or("unit has no Comandante identity")?;
    if general.identity.needs_target() {
        let v = target
            .and_then(|id| g.units.get(id))
            .filter(|v| {
                v.owner == actor && g.board.distance(u.plot, v.plot).is_some_and(|d| d <= 2)
            })
            .ok_or("retirement requires an owned land combat unit within two tiles")?;
        if r.units
            .get(&v.kind)
            .is_none_or(|d| d.domain != Domain::Land || !military(d))
        {
            return Err("retirement target must be a land combat unit".into());
        }
    } else if target.is_some() {
        return Err("this retirement has no target choice".into());
    }
    Ok(())
}
pub fn retire_general(
    r: &Ruleset,
    g: &mut Game,
    actor: PlayerId,
    id: UnitId,
    target: Option<UnitId>,
) {
    let plot = g.units.get(id).unwrap().plot;
    let identity = g.systems.civilization.generals[&id].identity;
    let nearby: Vec<_> = g
        .units
        .iter()
        .filter(|(_, u)| {
            u.owner == actor
                && g.board.distance(plot, u.plot).is_some_and(|d| d <= 2)
                && r.units
                    .get(&u.kind)
                    .is_some_and(|d| d.domain == Domain::Land && military(d))
        })
        .map(|(id, _)| id)
        .collect();
    use Comandante::*;
    match identity {
        AntonioPaez | SantiagoMarino | MarianoMontilla => {
            for unit in &nearby {
                let d = &r.units[&g.units.get(*unit).unwrap().kind];
                let affected = match identity {
                    AntonioPaez => {
                        matches!(d.class, UnitClass::LightCavalry | UnitClass::HeavyCavalry)
                    }
                    SantiagoMarino => matches!(d.class, UnitClass::Melee | UnitClass::AntiCavalry),
                    _ => true,
                };
                if affected {
                    let state = g.systems.civilization.units.entry(*unit).or_default();
                    if identity == MarianoMontilla {
                        state.district_strength += 4;
                    } else {
                        state.permanent_strength += 4;
                    }
                }
            }
        }
        AntonioJoseDeSucre => {
            let p = g.players.get(actor).unwrap();
            let key = r
                .units
                .iter()
                .filter(|(key, d)| {
                    d.domain == Domain::Land
                        && military(d)
                        && super::super::content_available(r, p, ContentKind::Unit, key)
                        && d.requirements
                            .technology
                            .as_ref()
                            .is_none_or(|k| p.technologies.contains(k))
                        && d.requirements
                            .civic
                            .as_ref()
                            .is_none_or(|k| p.civics.contains(k))
                })
                .max_by_key(|(key, d)| (d.melee, *key))
                .map(|(key, _)| key.clone());
            if let Some(key) = key
                && let Some(unit) = spawn(r, g, actor, &key, plot)
            {
                let _ = crate::tactics::grant_free_promotion(r, g, unit, 1);
                g.systems
                    .civilization
                    .units
                    .entry(unit)
                    .or_default()
                    .resource_exempt = true;
            }
        }
        GregorMacGregor => {
            let unit = target.unwrap();
            let _ = crate::tactics::grant_free_promotion(r, g, unit, 1);
            let value = r
                .units
                .get(&g.units.get(unit).unwrap().kind)
                .map_or(0, |d| d.gold_cost / 2);
            reward(
                r,
                g,
                actor,
                Yields {
                    gold: value,
                    ..Yields::ZERO
                },
            );
        }
        AntonioNarino => {
            if let Some(city) = g
                .cities
                .iter()
                .filter(|(_, c)| c.owner == actor)
                .min_by_key(|(id, c)| (g.board.distance(plot, c.plot), *id))
                .map(|(_, c)| c.plot)
            {
                spawn(r, g, actor, "trader", city);
            }
        }
        FranciscoPaulaSantander => g.players.get_mut(actor).unwrap().governor_titles += 1,
        ManuelPiar => {
            g.systems
                .civilization
                .units
                .entry(target.unwrap())
                .or_default()
                .permanent_strength += 7
        }
        JoseFelixRibas => {
            let enemies: Vec<_> = g
                .units
                .iter()
                .filter(|(_, u)| {
                    crate::systems::is_at_war(g, actor, u.owner)
                        && g.board.distance(plot, u.plot).is_some_and(|d| d <= 2)
                })
                .map(|(id, _)| id)
                .collect();
            for unit in enemies {
                let u = g.units.get_mut(unit).unwrap();
                u.hp = (u.hp - 30).max(0);
                if u.hp == 0 {
                    let owner = u.owner;
                    g.units.remove(unit);
                    g.players
                        .get_mut(owner)
                        .unwrap()
                        .units
                        .retain(|id| *id != unit);
                }
            }
        }
        RafaelUrdaneta => {
            for unit in &nearby {
                let movement = crate::query::unit_stats(r, g, *unit)
                    .map_or(crate::MovementPoints::ZERO, |s| s.movement);
                let u = g.units.get_mut(*unit).unwrap();
                u.reset_movement(movement);
                u.attacks_remaining = 1 + u32::from(u.kind == "warakaq");
            }
        }
    }
    for unit in nearby {
        if let Some(u) = g.units.get_mut(unit)
            && u.kind == "llanero"
        {
            u.hp = 100;
        }
    }
    g.systems
        .civilization
        .players
        .entry(actor)
        .or_default()
        .retired_generals
        .insert(identity);
    g.systems.civilization.generals.remove(&id);
    g.units.remove(id);
    g.players.get_mut(actor).unwrap().units.retain(|u| *u != id);
}
