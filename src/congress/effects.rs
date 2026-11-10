use super::*;
fn active(game: &Game, r: Resolution) -> impl Iterator<Item = &Enactment> {
    game.systems
        .congress
        .active
        .iter()
        .filter(move |e| e.resolution == r && e.expires > game.turn)
}
pub fn combat_modifier(game: &Game, class: &str) -> i32 {
    active(game, Resolution::MilitaryAdvisory)
        .filter(|e| matches!(&e.target,Target::UnitClass(c) if c==class))
        .map(|e| if e.side == Side::A { 5 } else { -5 })
        .sum()
}
pub fn production_percent(rules: &Ruleset, game: &Game, p: &Production) -> i32 {
    let mut n = 0;
    if let Production::Unit(k) = p
        && rules.units.get(k).is_some_and(|d| {
            !matches!(
                d.class,
                crate::rules::UnitClass::Civilian
                    | crate::rules::UnitClass::Religious
                    | crate::rules::UnitClass::Support
            )
        })
    {
        for e in active(game, Resolution::MercenaryCompanies) {
            if e.target == Target::Currency("production".into()) {
                n += if e.side == Side::A { -50 } else { 100 };
            }
        }
    }
    if let Production::Building(k) = p {
        for e in active(game, Resolution::GlobalEnergyTreaty) {
            if e.side == Side::A && e.target == Target::Building(k.clone()) {
                n += 100;
            }
        }
        for e in active(game, Resolution::UrbanDevelopment) {
            if e.side == Side::A
                && matches!(&e.target,Target::District(d) if rules.buildings.get(k).is_some_and(|b|b.district==*d))
            {
                n += 100;
            }
        }
    }
    if let Production::Project(k) = p {
        for e in active(game, Resolution::PublicWorks) {
            if matches!(&e.target,Target::Project(t) if t==k) {
                n += if e.side == Side::A { 100 } else { -50 };
            }
        }
    }
    n
}
pub fn production_allowed(rules: &Ruleset, game: &Game, p: &Production) -> bool {
    !matches!(p,Production::Building(k) if active(game,Resolution::UrbanDevelopment).any(|e|e.side==Side::B&&matches!(&e.target,Target::District(d) if rules.buildings.get(k).is_some_and(|b|b.district==*d))) || active(game,Resolution::GlobalEnergyTreaty).any(|e|e.side==Side::B&&e.target==Target::Building(k.clone())))
}
pub fn purchase_percent(game: &Game, currency: &str) -> i32 {
    active(game, Resolution::MercenaryCompanies)
        .filter(|e| matches!(&e.target,Target::Currency(c) if c==currency))
        .map(|e| if e.side == Side::A { 100 } else { -50 })
        .sum()
}
pub fn great_person_percent(game: &Game, class: &str) -> i32 {
    active(game, Resolution::Patronage)
        .filter(|e| matches!(&e.target,Target::GreatPersonClass(c) if c==class))
        .map(|e| if e.side == Side::A { 100 } else { -100 })
        .sum()
}
pub fn trade_yields(game: &Game, destination_owner: PlayerId) -> Yields {
    let n = active(game, Resolution::TradePolicy)
        .filter(|e| e.side == Side::A && e.target == Target::Player(destination_owner))
        .count() as i32;
    Yields {
        gold: n * 400,
        ..Yields::ZERO
    }
}
pub fn trade_allowed_from_facts(
    enactments: &[Enactment],
    turn: u32,
    a: PlayerId,
    b: PlayerId,
) -> bool {
    a == b
        || !enactments.iter().any(|e| {
            e.expires > turn
                && e.resolution == Resolution::TradePolicy
                && e.side == Side::B
                && (e.target == Target::Player(a) || e.target == Target::Player(b))
        })
}
pub fn trade_allowed(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    trade_allowed_from_facts(&game.systems.congress.active, game.turn, a, b)
}
pub fn luxury_amenity_delta(game: &Game, resource: &str, count: i32) -> i32 {
    active(game, Resolution::LuxuryPolicy)
        .filter(|e| matches!(&e.target,Target::Resource(r) if r==resource))
        .map(|e| {
            if e.side == Side::A {
                count.saturating_sub(1).max(0)
            } else {
                -i32::from(count > 0)
            }
        })
        .sum()
}

pub fn trade_capacity_bonus(game: &Game, actor: PlayerId) -> usize {
    active(game, Resolution::TradePolicy)
        .filter(|e| e.side == Side::A && e.target == Target::Player(actor))
        .count()
}
pub fn policy_allowed(game: &Game, policy: &str) -> bool {
    !active(game, Resolution::PolicyTreaty)
        .any(|e| e.side == Side::B && e.target == Target::Policy(policy.into()))
}
pub fn policy_favor(game: &Game, actor: PlayerId) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    active(game, Resolution::PolicyTreaty)
        .filter(|e| {
            e.side == Side::A && matches!(&e.target,Target::Policy(k) if p.policies.contains(k))
        })
        .count() as i32
}
