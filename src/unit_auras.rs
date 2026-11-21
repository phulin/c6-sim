//! Installed, contextual unit support. Queries do not mutate units or draw RNG.
use crate::{ids::UnitId, model::Game, modifier::RecipientLocation, rules::Ruleset};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strength {
    Combat,
    Religious,
}

/// Strongest matching same-owner source within its declared radius, excluding
/// the recipient itself. Distinct units sharing a hex are within radius zero.
/// Multiple sources never stack; zero is the baseline for absent support.
pub fn strength_bonus(rules: &Ruleset, game: &Game, id: UnitId, effect: Strength) -> i32 {
    let Some(unit) = game.units.get(id) else {
        return 0;
    };
    let Some(recipient) = rules.units.get(&unit.kind) else {
        return 0;
    };
    let Some(owner) = game.players.get(unit.owner) else {
        return 0;
    };
    let location = RecipientLocation {
        owner: unit.owner,
        plot: unit.plot,
    };
    owner
        .units
        .iter()
        .filter_map(|source_id| {
            let source = game.units.get(*source_id)?;
            if *source_id == id || !location.same_owner(source.owner) {
                return None;
            }
            let aura = rules.units.get(&source.kind)?.support_aura?;
            if aura.recipient_domain != recipient.domain
                || !location.within_radius(&game.board, source.plot, aura.range)
            {
                return None;
            }
            Some(match effect {
                Strength::Combat => aura.combat_strength,
                Strength::Religious => aura.religious_strength,
            })
        })
        .fold(0, i32::max)
}
