//! Ordinary Enkidu common-war profile. Stateless encounter facts; never select policy.
use crate::{
    ids::*,
    model::Game,
    rules::{Ruleset, UnitClass},
    yields::Yields,
};

fn has_enkidu(rules: &Ruleset, game: &Game, player: PlayerId) -> bool {
    game.players
        .get(player)
        .is_some_and(|p| super::traits::has(rules, p, super::traits::Trait::Enkidu))
}
/// Co-belligerents involving Gilgamesh and an actual shared non-Barbarian enemy.
pub fn common_war(rules: &Ruleset, game: &Game, a: PlayerId, b: PlayerId, enemy: PlayerId) -> bool {
    (has_enkidu(rules, game, a) || has_enkidu(rules, game, b))
        && a != b
        && !crate::systems::is_at_war(game, a, b)
        && [a, b].iter().all(|id| {
            game.players.get(*id).is_some_and(|p| {
                p.alive
                    && matches!(
                        p.kind,
                        crate::model::PlayerKind::Major | crate::model::PlayerKind::CityState
                    )
            })
        })
        && crate::systems::is_at_war(game, a, enemy)
        && crate::systems::is_at_war(game, b, enemy)
        && game
            .players
            .get(enemy)
            .is_some_and(|p| p.alive && p.kind != crate::model::PlayerKind::Barbarian)
}
pub fn declaration_exempt(rules: &Ruleset, game: &Game, actor: PlayerId, enemy: PlayerId) -> bool {
    has_enkidu(rules, game, actor)
        && game.systems.diplomacy.alliances.values().any(|a| {
            a.active(game)
                && a.partner(actor)
                    .is_some_and(|p| crate::systems::is_at_war(game, p, enemy))
        })
}
/// Gilgamesh's own +5; ordinary Military Alliance strength remains independent.
pub fn strength(rules: &Ruleset, game: &Game, actor: PlayerId, enemy: PlayerId) -> i32 {
    if has_enkidu(rules, game, actor)
        && game.players.iter().any(|(b, _)| {
            common_war(rules, game, actor, b, enemy)
                && crate::diplomacy::alliance(game, actor, b).is_some()
        })
    {
        5
    } else {
        0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recipient {
    pub unit: UnitId,
    pub owner: PlayerId,
}
/// Capture before damage, forced movement or city transfer. One globally nearest
/// eligible military unit, with stable UnitId ties; current ownership handles levies.
pub fn recipient(
    rules: &Ruleset,
    game: &Game,
    source: UnitId,
    enemy: PlayerId,
) -> Option<Recipient> {
    let u = game.units.get(source)?;
    // Ruleset-derived owner eligibility is independent of individual units.
    // Ordinary rosters without Enkidu stop here without scanning the unit pool.
    let partners: Vec<_> = game
        .players
        .iter()
        .filter_map(|(owner, _)| common_war(rules, game, u.owner, owner, enemy).then_some(owner))
        .collect();
    if partners.is_empty() {
        return None;
    }
    game.units
        .iter()
        .filter_map(|(id, v)| {
            if v.hp <= 0
                || !partners.contains(&v.owner)
                || rules.units.get(v.kind.as_str()).is_none_or(|d| {
                    matches!(
                        d.class,
                        UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                    )
                })
            {
                return None;
            }
            let distance = game.board.distance(u.plot, v.plot)?;
            (distance <= 5).then_some((distance, id, v.owner))
        })
        .min_by_key(|(distance, id, _)| (*distance, *id))
        .map(|(_, unit, owner)| Recipient { unit, owner })
}
/// Credit the assessed encounter award to the eligible recipient without
/// sharing it again.
pub fn share_xp(game: &mut Game, recipient: Option<Recipient>, gain: u32) {
    if let Some(r) = recipient
        && game
            .units
            .get(r.unit)
            .is_some_and(|u| u.owner == r.owner && u.hp > 0)
    {
        crate::tactics::award_experience(game, r.unit, gain);
    }
}
pub fn share_plunder(
    rules: &Ruleset,
    game: &mut Game,
    recipient: Option<Recipient>,
    reward: Yields,
    healing: i32,
) {
    // Current pillage table never awards food/production. Keep that boundary explicit.
    assert_eq!(
        (reward.food, reward.production),
        (0, 0),
        "unsupported pillage yield"
    );
    let Some(r) = recipient else { return };
    let Some(u) = game
        .units
        .get_mut(r.unit)
        .filter(|u| u.owner == r.owner && u.hp > 0)
    else {
        return;
    };
    u.hp = u.hp.saturating_add(healing).min(100);
    let p = game.players.get_mut(r.owner).expect("recipient owner");
    p.add_generated_gold_saturating(reward.gold);
    p.add_generated_faith_saturating(reward.faith);
    crate::research::credit_yields(rules, game, r.owner, reward.science, reward.culture);
}
