//! Capture disposition is an external decision. Razing removes authoritative entities.
use crate::{
    ids::*,
    lifecycle::{self, CityRaze, CityTransfer},
    model::*,
    rules::Ruleset,
    systems::CaptureDisposition,
};

pub(crate) const DISPOSITIONS: [CaptureDisposition; 3] = [
    CaptureDisposition::Keep,
    CaptureDisposition::Raze,
    CaptureDisposition::Liberate,
];

pub(crate) struct Plan {
    actor: PlayerId,
    city: CityId,
    previous_owner: PlayerId,
    resolution: Resolution,
}

enum Resolution {
    Keep,
    Raze(CityRaze),
    Liberate(CityTransfer),
}

pub(crate) fn prepare(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    choice: CaptureDisposition,
) -> Result<Plan, String> {
    let player = game.players.get(actor).ok_or("unknown actor")?;
    if !player.alive {
        return Err("player eliminated".into());
    }
    let pending = game
        .systems
        .pending_captures
        .get(&city)
        .ok_or("city has no pending disposition")?;
    let state = game.cities.get(city).ok_or("missing captured city")?;
    if state.owner != actor || pending.captor != actor {
        return Err("captured city is not owned".into());
    }
    let resolution = match choice {
        CaptureDisposition::Keep => Resolution::Keep,
        CaptureDisposition::Raze => {
            let before_occupation =
                crate::diplomacy::owner_before_occupation(game, city, pending.previous_owner);
            if state.founder == actor || before_occupation == actor {
                return Err("city disposition unavailable".into());
            }
            if rules.id == crate::content::STOCK_RULESET_ID
                && [state.founder, before_occupation]
                    .into_iter()
                    .any(|owner| crate::diplomacy::alliance(game, actor, owner).is_some())
            {
                return Err(
                    "cannot raze a city whose founder or owner before occupation is an ally".into(),
                );
            }
            Resolution::Raze(
                lifecycle::prepare_city_raze(game, city)
                    .map_err(|_| "city disposition unavailable")?,
            )
        }
        CaptureDisposition::Liberate => {
            Resolution::Liberate(CityTransfer::prepare_liberation(rules, game, city)?)
        }
    };
    Ok(Plan {
        actor,
        city,
        previous_owner: pending.previous_owner,
        resolution,
    })
}

impl Plan {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            city,
            previous_owner,
            resolution,
        } = self;
        game.systems.pending_captures.remove(&city);
        match resolution {
            Resolution::Keep => {
                crate::diplomacy::record_city_occupation(game, actor, city, previous_owner);
                vec![format!("Kept captured city {}", city.0)]
            }
            Resolution::Raze(raze) => {
                crate::diplomacy::record_city_raze(game, actor, city, previous_owner);
                lifecycle::apply_city_raze(rules, game, raze);
                vec![format!("Razed captured city {}", city.0)]
            }
            Resolution::Liberate(transfer) => {
                let founder = transfer.recipient();
                transfer.apply(rules, game);
                let state = game.cities.get_mut(city).unwrap();
                state.occupied = false;
                state.liberator = Some(actor);
                state.set_loyalty(100);
                if rules.id != crate::content::STOCK_RULESET_ID
                    || game.players.get(founder).unwrap().kind != PlayerKind::CityState
                {
                    crate::diplomacy::peace_after_liberation(game, actor, founder);
                }
                super::emit_game_event(game, super::GameEvent::CityLiberated { actor, city });
                vec![format!("Liberated city {} to {}", city.0, founder.0)]
            }
        }
    }
}
