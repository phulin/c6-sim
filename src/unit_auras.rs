//! Installed, contextual unit support. Queries do not mutate units or draw RNG.
use crate::{
    ids::{PlayerId, PlotId, UnitId},
    model::Game,
    modifier::RecipientLocation,
    rules::Ruleset,
};
use std::collections::BTreeMap;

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

/// Sample the strongest movement support at each covered hex once per activation.
pub(crate) fn start_movement_bonuses(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    units: &[UnitId],
) -> BTreeMap<PlotId, u8> {
    let geometry = game.board.geometry();
    let mut bonuses = BTreeMap::<_, u8>::new();
    for &id in units {
        let Some(unit) = game.units.get(id) else {
            continue;
        };
        if unit.owner != owner || unit.hp <= 0 {
            continue;
        }
        let bonus = rules
            .units
            .get(&unit.kind)
            .map_or(0, |definition| definition.adjacent_start_movement_bonus);
        if bonus == 0 || game.board.get(unit.plot).is_none() {
            continue;
        }
        let mut neighbors = [PlotId(0); 6];
        for plot in std::iter::once(unit.plot).chain(
            geometry
                .neighbors_into(unit.plot, &mut neighbors)
                .iter()
                .copied(),
        ) {
            let current = bonuses.entry(plot).or_default();
            *current = (*current).max(bonus);
        }
    }
    bonuses
}
