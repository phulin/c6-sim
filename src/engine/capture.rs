//! Capture disposition is an external decision. Razing removes authoritative entities.
use crate::{ids::*, model::*, rules::Ruleset, systems::CaptureDisposition};

pub(crate) fn validate(
    rules: &Ruleset,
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
            crate::captured_infrastructure::prepare(rules, game, city, c.founder).map(|_| ())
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
            super::transfer_city(rules, game, city, founder).expect("liberation validated");
            let c = game.cities.get_mut(city).unwrap();
            c.occupied = false;
            c.loyalty = 100;
            crate::diplomacy::peace_after_liberation(game, actor, founder);
            super::emit_game_event(game, super::GameEvent::CityLiberated { actor, city });
            vec![format!("Liberated city {} to {}", city.0, founder.0)]
        }
    }
}

pub use crate::lifecycle::raze_city as raze;
