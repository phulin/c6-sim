use super::*;
fn active(game: &Game, r: Resolution) -> impl Iterator<Item = &Enactment> + Clone {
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
    if let Production::Building(k) = p {
        for e in active(game, Resolution::GlobalEnergyTreaty) {
            if e.side == Side::A && matches!(&e.target, Target::Building(key) if key == k.as_str())
            {
                n += 100;
            }
        }
        n += building_district_production_percent(rules, game, k.as_str());
    }
    if let Production::Project(k) = p {
        for e in active(game, Resolution::PublicWorks) {
            if matches!(&e.target,Target::Project(t) if t == k.as_str()) {
                n += if e.side == Side::A { 100 } else { -50 };
            }
        }
    }
    n
}
pub(crate) fn building_district_production_percent(
    rules: &Ruleset,
    game: &Game,
    building: &str,
) -> i32 {
    let Some(def) = rules.buildings.get(building) else {
        return 0;
    };
    active(game, Resolution::UrbanDevelopment)
        .filter(|e| {
            e.side == Side::A && matches!(&e.target, Target::District(d) if *d == def.district)
        })
        .map(|_| 100)
        .sum()
}

fn building_bans(game: &Game) -> impl Iterator<Item = &Target> + Clone {
    active(game, Resolution::UrbanDevelopment)
        .filter(|e| e.side == Side::B && matches!(e.target, Target::District(_)))
        .chain(
            active(game, Resolution::GlobalEnergyTreaty)
                .filter(|e| e.side == Side::B && matches!(e.target, Target::Building(_))),
        )
        .map(|e| &e.target)
}

fn blocks_building(rules: &Ruleset, kind: &str, target: &Target) -> bool {
    match target {
        Target::District(district) => rules
            .buildings
            .get(kind)
            .is_some_and(|def| def.district == *district),
        Target::Building(building) => kind == building,
        _ => false,
    }
}

pub fn production_allowed(rules: &Ruleset, game: &Game, p: &Production) -> bool {
    !matches!(p, Production::Building(kind)
        if building_bans(game).any(|target| blocks_building(rules, kind, target)))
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

pub(crate) fn great_person_points_blocked(game: &Game, class: crate::culture::Class) -> bool {
    active(game, Resolution::Patronage).any(|e| {
        e.side == Side::B && matches!(&e.target, Target::GreatPersonClass(c) if c == class.key())
    })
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
    !trade_policy_applies(game, a, b)
        || trade_allowed_from_facts(&game.systems.congress.active, game.turn, a, b)
}

pub(super) fn trade_policy_applies(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    game.ruleset_id != crate::content::STOCK_RULESET_ID
        || [a, b].into_iter().all(|id| {
            game.players
                .get(id)
                .is_some_and(|player| player.kind == PlayerKind::Major)
        })
}
pub fn luxury_amenity_delta(game: &Game, resource: &str, count: i32) -> i32 {
    let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    active(game, Resolution::LuxuryPolicy)
        .filter(|e| matches!(&e.target,Target::Resource(r) if r==resource))
        .map(|e| {
            if e.side == Side::A {
                let delta = count.saturating_sub(1);
                if stock { delta } else { delta.max(0) }
            } else {
                -i32::from(stock || count > 0)
            }
        })
        .fold(0i32, i32::saturating_add)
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
pub fn policy_favor(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    let enabled = crate::ordinary_content::policy_effects_enabled(rules, game, actor);
    active(game, Resolution::PolicyTreaty)
        .filter(|e| {
            enabled && e.side == Side::A && matches!(&e.target,Target::Policy(k) if p.policies.contains(k) && crate::ordinary_content::policy_allowed(rules, game, actor, k).is_ok())
        })
        .count() as i32
}
