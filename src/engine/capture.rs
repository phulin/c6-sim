//! Capture disposition is an external decision. Razing removes authoritative entities.
use crate::{ids::*, model::*, rules::Ruleset, systems::CaptureDisposition};

pub(crate) fn validate(
    game: &Game,
    actor: PlayerId,
    city: CityId,
    choice: CaptureDisposition,
) -> Result<(), String> {
    let pending = game
        .systems
        .pending_captures
        .get(&city)
        .ok_or("city has no pending disposition")?;
    let c = game.cities.get(city).ok_or("missing captured city")?;
    if c.owner != actor || pending.captor != actor {
        return Err("captured city is not owned".into());
    }
    match choice {
        CaptureDisposition::Keep => Ok(()),
        CaptureDisposition::Raze if !crate::capital::is_protected(game, city) => Ok(()),
        CaptureDisposition::Liberate if c.founder != actor && game.players.contains(c.founder) => {
            Ok(())
        }
        _ => Err("city disposition unavailable".into()),
    }
}

pub(crate) fn apply(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    choice: CaptureDisposition,
) -> Vec<String> {
    let pending = game
        .systems
        .pending_captures
        .remove(&city)
        .expect("capture validated");
    match choice {
        CaptureDisposition::Keep => {
            vec![format!("Kept captured city {}", city.0)]
        }
        CaptureDisposition::Raze => {
            crate::diplomacy::record_city_capture(game, actor, city, pending.previous_owner, true);
            raze(rules, game, city).expect("raze validated");
            vec![format!("Razed captured city {}", city.0)]
        }
        CaptureDisposition::Liberate => {
            let founder = game.cities.get(city).unwrap().founder;
            game.players.get_mut(founder).unwrap().alive = true;
            super::transfer_city(game, city, founder).expect("liberation validated");
            let c = game.cities.get_mut(city).unwrap();
            c.occupied = false;
            c.loyalty = 100;
            crate::diplomacy::peace_after_liberation(game, actor, founder);
            super::emit_game_event(game, super::GameEvent::CityLiberated { actor, city });
            vec![format!("Liberated city {} to {}", city.0, founder.0)]
        }
    }
}

/// Removes a non-original-capital city and all physical development on its territory.
/// Historical observations remain in fog of war until the observer sees the plots again.
pub fn raze(rules: &Ruleset, game: &mut Game, city: CityId) -> Result<(), String> {
    let c = game.cities.get(city).ok_or("unknown city")?;
    if crate::capital::is_protected(game, city) {
        return Err("original capital cannot be razed".into());
    }
    let owner = c.owner;
    game.players
        .get_mut(owner)
        .unwrap()
        .cities
        .retain(|id| *id != city);
    crate::capital::city_lost(game, owner, city);
    crate::trade::city_removed(game, city);
    crate::culture::on_city_removed(game, city);
    let c = game.cities.remove(city).unwrap();
    let districts = c.districts;
    for id in &districts {
        game.districts.remove(*id);
        game.systems.tactics.pillaged_buildings.remove(id);
    }
    for plot in &c.territory {
        if let Some(p) = game.board.get_mut(*plot) {
            if p.owner == Some(c.owner) {
                p.owner = None;
            }
            if p.city == Some(city) {
                p.city = None;
            }
            if p.district.is_some_and(|d| districts.contains(&d)) {
                p.district = None;
            }
            p.wonder = None;
        }
    }
    for (_, p) in game.players.iter_mut() {
        for g in &mut p.governors {
            if g.city == Some(city) {
                g.city = None;
                g.established_turn = 0;
            }
        }
    }
    game.world.wonders.retain(|_, id| *id != city);
    for (_, religion) in game.world.religions.iter_mut() {
        if religion.holy_city == Some(city) {
            religion.holy_city = None;
        }
    }
    game.systems.pending_captures.remove(&city);
    game.systems.diplomacy.defections.remove(&city);
    game.systems.diplomacy.defection_rejections.remove(&city);
    game.systems.diplomacy.free_city_pressure.remove(&city);
    game.systems
        .diplomacy
        .fez_converted
        .retain(|(_, id)| *id != city);
    game.systems.tactics.city_attacks.remove(&city);
    game.systems.city_economy.cities.remove(&city);
    crate::environment::disconnect_city_power(game, c.owner, city);
    game.systems
        .religion
        .converted
        .retain(|(_, id)| *id != city);
    game.systems.religion.dar_e_mehr_since.remove(&city);
    crate::espionage::reconcile(rules, game);
    let _ = crate::air::reconcile(rules, game);
    Ok(())
}
