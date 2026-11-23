use super::*;
use crate::lifecycle::{CityTransfer, FreeCityTransfer};

/// Commit a Loyalty accession before exposing its recipient's decision.
pub(super) fn commit_loyalty_disposition(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    intent: DefectionIntent,
    events: &mut Vec<String>,
) -> Result<(), String> {
    let transfer =
        if intent.kind == DefectionKind::FreeCity && rules.id == crate::content::STOCK_RULESET_ID {
            CityTransfer::prepare_loyalty_accession(rules, game, city, intent.recipient)?
        } else {
            CityTransfer::prepare(rules, game, city, intent.recipient)?
        };
    let has_decision = game.players.get(intent.recipient).unwrap().alive;
    let identity = has_decision.then(|| CityIdentity::take(game, city));
    transfer.apply(rules, game);
    if let Some(identity) = identity {
        identity.restore(game, city);
        game.systems.diplomacy.defections.insert(city, intent);
    }
    let state = game.cities.get_mut(city).unwrap();
    state.set_loyalty(100);
    state.occupied = false;
    loyalty::settle_loyalty_city_loss(rules, game, intent.previous_owner);
    reconcile_borders(rules, game, city, events);
    if !has_decision {
        keep_defection(game, city, intent, events);
    }
    Ok(())
}

pub(crate) struct DefectionResponse {
    city: CityId,
    intent: DefectionIntent,
    refusal: Option<FreeCityTransfer>,
}

pub(crate) fn prepare_defection_response(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    accept: bool,
) -> Result<DefectionResponse, String> {
    require_diplomatic_actor_kind(diplomatic_actor(game, actor)?, false)?;
    let intent = game
        .systems
        .diplomacy
        .defections
        .get(&city)
        .copied()
        .filter(|intent| intent.recipient == actor && valid_defection(game, city, intent))
        .ok_or("no pending city defection")?;
    let refusal = (!accept)
        .then(|| FreeCityTransfer::prepare(rules, game, city))
        .transpose()?;
    Ok(DefectionResponse {
        city,
        intent,
        refusal,
    })
}

impl DefectionResponse {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            city,
            intent,
            refusal,
        } = self;
        let actor = intent.recipient;
        let mut events = Vec::new();
        if let Some(transfer) = refusal {
            let mut identity = CityIdentity::take(game, city);
            identity.pressure.insert(actor, 0);
            identity.rejections.insert(actor);
            loyalty::commit_free_city_transfer(rules, game, city, transfer);
            identity.restore(game, city);
            reconcile_borders(rules, game, city, &mut events);
            events.push(format!("City {} became a Free City after refusal", city.0));
        } else {
            keep_defection(game, city, intent, &mut events);
        }
        events
    }
}

fn keep_defection(
    game: &mut Game,
    city: CityId,
    intent: DefectionIntent,
    events: &mut Vec<String>,
) {
    let state = &mut game.systems.diplomacy;
    state.defections.remove(&city);
    state.free_city_pressure_units.remove(&city);
    state.defection_rejections.remove(&city);
    if intent.kind == DefectionKind::FreeCity
        && let Some(moment) =
            crate::environment::city_return_to_original_owner(game, intent.recipient, city)
    {
        historic_moment(game, intent.recipient, moment);
    }
    events.push(format!("Kept city {} after Loyalty accession", city.0));
}

/// City identity crosses the ownership change that clears transient decisions.
struct CityIdentity {
    pressure: BTreeMap<PlayerId, i64>,
    rejections: BTreeSet<PlayerId>,
}

impl CityIdentity {
    fn take(game: &mut Game, city: CityId) -> Self {
        let state = &mut game.systems.diplomacy;
        Self {
            pressure: state
                .free_city_pressure_units
                .remove(&city)
                .unwrap_or_default(),
            rejections: state.defection_rejections.remove(&city).unwrap_or_default(),
        }
    }

    fn restore(self, game: &mut Game, city: CityId) {
        let state = &mut game.systems.diplomacy;
        if !self.pressure.is_empty() {
            state.free_city_pressure_units.insert(city, self.pressure);
        }
        if !self.rejections.is_empty() {
            state.defection_rejections.insert(city, self.rejections);
        }
    }
}

fn reconcile_borders(rules: &Ruleset, game: &mut Game, city: CityId, events: &mut Vec<String>) {
    let plots = game.cities.get(city).unwrap().territory.clone();
    finish_action(rules, game, events);
    border_expulsion::relocate(
        rules,
        game,
        border_expulsion::AccessLoss::LoyaltyFlip(&plots),
        events,
    );
}
