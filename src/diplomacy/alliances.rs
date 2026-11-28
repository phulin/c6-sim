use super::*;
use crate::model::DistrictKind;
use crate::{
    civilization::traits::Trait, culture::Class, research::ResearchKind,
    standard_rules::definition_order,
};

const RAW_POINT: u32 = 25;
const LEVEL_TWO_EXPERIENCE: u32 = 8000;
const LEVEL_THREE_EXPERIENCE: u32 = 24000;
const STANDARD_EUREKA_INTERVAL: u64 = 30;
const CRITICAL_ALLIANCE_TECHNOLOGIES: &[&str] = &[
    "rocketry",
    "nuclear_fission",
    "lasers",
    "stealth_technology",
    "nuclear_fusion",
    "seasteads",
    "advanced_ai",
    "advanced_power_cells",
    "cybernetics",
    "smart_materials",
    "predictive_systems",
    "offworld_mission",
];
pub(crate) const CULTURE_SHARE_DIVISOR: i32 = 10;
pub(crate) const TOURISM_SHARE_DIVISOR: i32 = 5;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Alliance {
    pub a: PlayerId,
    pub b: PlayerId,
    pub kind: AllianceKind,
    /// Hundredths of alliance experience; retained across renewals.
    pub experience: u32,
    pub until: u32,
    /// Eligible rounds for authored games and stock saves without a known declaration.
    pub boost_elapsed: u32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct StockAllianceDeclaration {
    pub turn: u32,
    pub agreement: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renewal: Option<StockAllianceRenewal>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct StockAllianceRenewal {
    pub turn: u32,
    pub offer: u32,
    /// The original agreement's end, independently of the renewed Alliance.
    pub initial_until: u32,
}

impl StockAllianceDeclaration {
    pub fn declared_turn(self) -> u32 {
        self.renewal.map_or(self.turn, |renewal| renewal.turn)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllianceProgress {
    pub active: bool,
    pub level: u8,
    /// Total experience needed to reach the next level, in hundredths.
    pub next_level_threshold: Option<u32>,
    /// Rounds between Eurekas for an active Level 2 or 3 Research Alliance.
    pub eureka_interval: Option<u32>,
}

impl Alliance {
    pub fn active(&self, game: &Game) -> bool {
        self.until > game.turn && self.partners_at_peace(game)
    }
    fn partners_at_peace(&self, game: &Game) -> bool {
        [self.a, self.b]
            .iter()
            .all(|&id| game.players.get(id).is_some_and(|p| p.alive))
            && !is_at_war(game, self.a, self.b)
    }
    /// Level at Standard speed, also used at all speeds by authored rules.
    pub fn level(&self) -> u8 {
        level_at_thresholds(self.experience, standard_thresholds())
    }
    pub fn level_at(&self, game: &Game) -> u8 {
        level_at_thresholds(self.experience, level_thresholds(game))
    }
    pub fn progress(&self, game: &Game) -> AllianceProgress {
        let active = self.active(game);
        let thresholds = level_thresholds(game);
        let level = level_at_thresholds(self.experience, thresholds);
        AllianceProgress {
            active,
            level,
            next_level_threshold: thresholds.get(usize::from(level - 1)).copied(),
            eureka_interval: (active && level >= 2 && self.kind == AllianceKind::Research)
                .then(|| research_alliance_eureka_interval(game)),
        }
    }
    pub fn partner(&self, p: PlayerId) -> Option<PlayerId> {
        if p == self.a {
            Some(self.b)
        } else if p == self.b {
            Some(self.a)
        } else {
            None
        }
    }
    fn grants_shared_visibility(&self, game: &Game) -> bool {
        self.kind == AllianceKind::Military && self.level_at(game) >= 2
    }
    fn shares_city_culture(&self, game: &Game) -> bool {
        self.kind == AllianceKind::Cultural && self.level_at(game) >= 3
    }
}

fn standard_thresholds() -> [u32; 2] {
    [LEVEL_TWO_EXPERIENCE, LEVEL_THREE_EXPERIENCE]
}

fn level_thresholds(game: &Game) -> [u32; 2] {
    if game.ruleset_id != crate::content::STOCK_RULESET_ID {
        return standard_thresholds();
    }
    let speed = u64::from(crate::environment::speed_percent(game));
    standard_thresholds().map(|points| {
        let raw = u64::from(points / RAW_POINT) * speed / 100;
        (raw * u64::from(RAW_POINT)).min(u64::from(u32::MAX)) as u32
    })
}

fn level_at_thresholds(experience: u32, [level_two, level_three]: [u32; 2]) -> u8 {
    if experience >= level_three {
        3
    } else if experience >= level_two {
        2
    } else {
        1
    }
}

fn stock_alliance_duration(game: &Game) -> u32 {
    match crate::environment::speed_percent(game) {
        50 => 20,
        67 => 25,
        150 => 40,
        300 => 60,
        _ => 30,
    }
}

pub(super) fn stock_alliance_until(game: &Game, declared: u32) -> u32 {
    declared
        .saturating_add(stock_alliance_duration(game))
        .saturating_add(1)
}

fn stock_alliance_declaration(
    game: &Game,
    key: u64,
    alliance: &Alliance,
) -> Option<StockAllianceDeclaration> {
    let state = &game.systems.diplomacy;
    if let Some(&declaration) = state.stock_alliance_declarations.get(&key) {
        return Some(declaration);
    }

    // Old saves can recover the declaration from their one matching retained deal.
    let mut matching = state.treaties.iter().filter_map(|treaty| {
        let offer = state.offers.get(treaty.agreement as usize)?;
        if treaty.from != offer.proposer
            || treaty.to != offer.target
            || Diplomacy::key(treaty.from, treaty.to) != key
            || treaty.until != alliance.until
            || treaty.terms.alliance != Some(alliance.kind)
            || offer.outcome != Some(OfferOutcome::Accepted)
        {
            return None;
        }
        Some(StockAllianceDeclaration {
            turn: treaty.until.checked_sub(offer.duration)?,
            agreement: treaty.agreement,
            renewal: None,
        })
    });
    let declared = matching.next()?;
    (matching.next().is_none() && declared.turn <= game.turn).then_some(declared)
}

pub(super) struct AllianceRenewal {
    key: u64,
    declaration: StockAllianceDeclaration,
    pub kind: AllianceKind,
    initial_until: u32,
}

impl AllianceRenewal {
    pub(super) fn prepare(game: &Game, actor: PlayerId, target: PlayerId) -> Result<Self, String> {
        if !super::treaties::has_permanent_alliance(game, actor, target)
            || !contact(game, actor, target)
            || ![actor, target].into_iter().all(|id| {
                game.players
                    .get(id)
                    .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
            })
        {
            return Err("Renew Alliance requires permanent teammates".into());
        }
        if [actor, target].into_iter().any(|id| {
            !game
                .players
                .get(id)
                .is_some_and(|player| player.civics.contains("civil_service"))
        }) {
            return Err("both partners require Civil Service".into());
        }
        let key = Diplomacy::key(actor, target);
        let alliance = game
            .systems
            .diplomacy
            .alliances
            .get(&key)
            .filter(|alliance| alliance.partner(actor) == Some(target))
            .filter(|_| {
                game.diplomacy
                    .relation(actor, target)
                    .is_some_and(|relation| relation.alliance && !relation.at_war)
            })
            .ok_or("Renew Alliance requires an existing typed Alliance")?;
        let declaration = stock_alliance_declaration(game, key, alliance)
            .ok_or("Renew Alliance requires an Alliance declaration turn")?;
        let due = u64::from(declaration.declared_turn()) + u64::from(stock_alliance_duration(game));
        if due > u64::from(game.turn) + 5 {
            return Err(
                "Renew Alliance is available when the Alliance has five turns or less remaining"
                    .into(),
            );
        }
        Ok(Self {
            key,
            declaration,
            kind: alliance.kind,
            initial_until: declaration
                .renewal
                .map_or(alliance.until, |renewal| renewal.initial_until),
        })
    }

    pub(super) fn apply(mut self, game: &mut Game, offer: u32) -> Vec<String> {
        let until = stock_alliance_until(game, game.turn);
        let state = &mut game.systems.diplomacy;
        state.alliances.get_mut(&self.key).unwrap().until = until;
        self.declaration.renewal = Some(StockAllianceRenewal {
            turn: game.turn,
            offer,
            initial_until: self.initial_until,
        });
        state
            .stock_alliance_declarations
            .insert(self.key, self.declaration);
        vec!["Alliance renewed".into()]
    }
}

/// Eligible Research Alliance rounds per Eureka opportunity at the saved Game Speed.
pub fn research_alliance_eureka_interval(game: &Game) -> u32 {
    if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        return stock_alliance_duration(game);
    }
    let speed = u64::from(crate::environment::speed_percent(game));
    (STANDARD_EUREKA_INTERVAL * speed / 100).max(1) as u32
}

pub fn alliance(game: &Game, a: PlayerId, b: PlayerId) -> Option<&Alliance> {
    game.systems
        .diplomacy
        .alliances
        .get(&Diplomacy::key(a, b))
        .filter(|a| a.active(game))
}
pub(crate) fn alliance_favor(game: &Game, actor: PlayerId) -> i64 {
    game.systems
        .diplomacy
        .alliances
        .values()
        .filter(|a| a.partner(actor).is_some() && a.active(game))
        .map(|a| i64::from(a.level_at(game)))
        .sum()
}
pub fn alliance_trade_yields(game: &Game, owner: PlayerId, destination: PlayerId) -> Yields {
    let mut y = Yields::ZERO;
    if let Some(a) = alliance(game, owner, destination) {
        match a.kind {
            AllianceKind::Research => y.science = 200,
            AllianceKind::Cultural => y.culture = 200,
            AllianceKind::Religious => y.faith = 200,
            AllianceKind::Economic => y.gold = 400,
            AllianceKind::Military => {}
        }
    }
    y
}
/// Incoming routes grant the destination partner a smaller alliance yield.
pub fn alliance_incoming_yields(game: &Game, owner: PlayerId, origin: PlayerId) -> Yields {
    let mut y = Yields::ZERO;
    if let Some(a) = alliance(game, owner, origin) {
        match a.kind {
            AllianceKind::Research => y.science = 100,
            AllianceKind::Cultural => y.culture = 100,
            AllianceKind::Religious => y.faith = 100,
            AllianceKind::Economic => y.gold = 200,
            AllianceKind::Military => {}
        }
    }
    y
}
pub fn alliance_no_pressure(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    alliance(game, a, b).is_some_and(|a| a.kind == AllianceKind::Cultural)
}
pub fn alliance_no_religious_pressure(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    alliance(game, a, b).is_some_and(|a| a.kind == AllianceKind::Religious)
}
fn ongoing_diplomatic_war(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    a != b
        && game.diplomacy.relation(a, b).is_some_and(|r| r.at_war)
        && [a, b].into_iter().all(|id| {
            game.players.get(id).is_some_and(|p| {
                p.alive && matches!(p.kind, PlayerKind::Major | PlayerKind::CityState)
            })
        })
}

pub fn alliance_combat_bonus(game: &Game, actor: PlayerId, target: PlayerId) -> i32 {
    if !game
        .players
        .get(target)
        .is_some_and(|p| p.kind == PlayerKind::Major)
        || !ongoing_diplomatic_war(game, actor, target)
    {
        return 0;
    }
    if game.systems.diplomacy.alliances.values().any(|a| {
        a.active(game)
            && a.kind == AllianceKind::Military
            && a.partner(actor)
                .is_some_and(|p| ongoing_diplomatic_war(game, p, target))
    }) {
        5
    } else {
        0
    }
}
pub fn alliance_religious_combat_bonus(game: &Game, actor: PlayerId, target: ReligionId) -> i32 {
    if game.systems.diplomacy.alliances.values().any(|a| {
        a.active(game)
            && a.kind == AllianceKind::Religious
            && a.level_at(game) >= 2
            && a.partner(actor).is_some_and(|p| {
                game.players
                    .get(p)
                    .is_some_and(|p| p.religion != Some(target))
            })
            && game
                .players
                .get(actor)
                .is_some_and(|p| p.religion != Some(target))
    }) {
        10
    } else {
        0
    }
}
pub fn alliance_science_percent(game: &Game, actor: PlayerId) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    let selected = p.research.selected.as_deref();
    let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    if game.systems.diplomacy.alliances.values().any(|a| {
        a.active(game)
            && a.kind == AllianceKind::Research
            && a.level_at(game) >= 3
            && a.partner(actor)
                .and_then(|id| game.players.get(id))
                .is_some_and(|q| {
                    let partner_selected = q.research.selected.as_deref();
                    (selected == partner_selected && (stock || selected.is_some()))
                        || selected.is_some_and(|t| q.technologies.contains(t))
                        || partner_selected.is_some_and(|t| p.technologies.contains(t))
                })
    }) {
        10
    } else {
        0
    }
}
/// An active level-two or higher Military Alliance with either partner in an ongoing diplomatic war.
pub fn allied_common_war(game: &Game, actor: PlayerId) -> bool {
    game.systems.diplomacy.alliances.values().any(|a| {
        a.active(game)
            && a.kind == AllianceKind::Military
            && a.level_at(game) >= 2
            && a.partner(actor).is_some_and(|p| {
                game.players.iter().any(|(other, _)| {
                    ongoing_diplomatic_war(game, actor, other)
                        || ongoing_diplomatic_war(game, p, other)
                })
            })
    })
}
pub fn alliance_free_promotion(game: &Game, actor: PlayerId) -> bool {
    game.systems.diplomacy.alliances.values().any(|a| {
        a.active(game)
            && a.kind == AllianceKind::Military
            && a.level_at(game) >= 3
            && a.partner(actor).is_some()
    })
}
pub fn alliance_shared_visibility(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    alliance(game, a, b).is_some_and(|a| a.grants_shared_visibility(game))
}
pub(crate) fn alliances_sharing_visibility(
    game: &Game,
) -> impl Iterator<Item = (PlayerId, PlayerId)> + '_ {
    game.systems
        .diplomacy
        .alliances
        .values()
        .filter(|alliance| alliance.grants_shared_visibility(game) && alliance.active(game))
        .map(|alliance| (alliance.a, alliance.b))
}
pub fn alliance_shared_suzerain(game: &Game, actor: PlayerId, cs: PlayerId) -> bool {
    game.systems.diplomacy.alliances.values().any(|a| {
        a.active(game)
            && a.kind == AllianceKind::Economic
            && a.level_at(game) >= 3
            && a.partner(actor)
                .is_some_and(|p| suzerain(game, cs) == Some(p))
    })
}
pub(crate) fn cultural_alliance_partner(game: &Game, actor: PlayerId) -> Option<PlayerId> {
    game.systems
        .diplomacy
        .alliances
        .values()
        .find_map(|alliance| {
            let partner = alliance.partner(actor)?;
            (alliance.shares_city_culture(game) && alliance.active(game)).then_some(partner)
        })
}

pub(crate) fn stock_alliance_city_culture_share(city_culture_q8: i32) -> i64 {
    const CULTURE_SHARE_Q8: i64 = 25;
    (i64::from(city_culture_q8) * CULTURE_SHARE_Q8).div_euclid(256)
}

/// Compute the Level 3 share from supplied city subtotals in hundredths.
pub fn alliance_culture_sharing(
    game: &Game,
    actor: PlayerId,
    partner: PlayerId,
    city_culture: i32,
    city_tourism: i32,
) -> (i32, i32) {
    if alliance(game, actor, partner).is_some_and(|a| a.shares_city_culture(game)) {
        (
            city_culture / CULTURE_SHARE_DIVISOR,
            city_tourism / TOURISM_SHARE_DIVISOR,
        )
    } else {
        (0, 0)
    }
}
pub fn alliance_religious_faith(game: &Game, actor: PlayerId) -> i32 {
    game.systems
        .diplomacy
        .alliances
        .values()
        .filter(|a| a.active(game) && a.kind == AllianceKind::Religious && a.level_at(game) >= 3)
        .filter_map(|a| a.partner(actor))
        .filter_map(|p| game.players.get(p)?.religion)
        .map(|r| {
            game.cities
                .iter()
                .filter(|(_, c)| c.owner == actor)
                .map(|(_, c)| c.religion_followers.get(&r).copied().unwrap_or(0) as i32 * 100)
                .sum::<i32>()
        })
        .sum()
}
fn authored_alliance_points(rules: &Ruleset, game: &Game, a: &Alliance) -> u32 {
    let mut xp = 100;
    for (from, to) in [(a.a, a.b), (a.b, a.a)] {
        if game.trade_routes.iter().any(|(_, r)| {
            r.owner == from
                && game
                    .cities
                    .get(r.destination)
                    .is_some_and(|c| c.owner == to)
        }) {
            xp += 25 * crate::civilization::complete::alliance_experience_percent(game, a.a, a.b)
                / 100;
        }
        xp += crate::ordinary_content::alliance_points_per_turn(rules, game, from);
        xp += crate::government::abilities(rules, game, from).map_or(0, |a| a.alliance_points);
    }
    xp +=
        crate::civilization::complete::alliance_common_war_experience(rules, game, a.a, a.b) as i32;
    xp += (ibrahim_alliance_experience(game, a.a, a.b)
        + ibrahim_alliance_experience(game, a.b, a.a)) as i32;
    xp as u32
}

fn stock_alliance_points(rules: &Ruleset, game: &Game, a: &Alliance) -> u32 {
    let partners = [a.a, a.b];
    let [first, second] = partners.map(|p| game.players.get(p).unwrap());
    let mut xp = i64::from(4 * RAW_POINT);
    let route_directions = [(a.a, a.b), (a.b, a.a)]
        .into_iter()
        .filter(|&(from, to)| {
            game.trade_routes.iter().any(|(_, route)| {
                route.owner == from
                    && game
                        .cities
                        .get(route.destination)
                        .is_some_and(|c| c.owner == to)
                    && route.is_operating(game)
            })
        })
        .count() as u32;
    let route_bonus = [first, second]
        .into_iter()
        .filter(|p| civilization::traits::has(rules, p, Trait::MediterraneanBride))
        .count() as u32;
    xp += i64::from(route_directions * (1 + route_bonus) * RAW_POINT);

    for (from, to) in [(a.a, a.b), (a.b, a.a)] {
        xp += i64::from(crate::ordinary_content::alliance_points_per_turn(
            rules, game, from,
        ));
        xp += i64::from(
            crate::government::abilities(rules, game, from).map_or(0, |g| g.alliance_points),
        );
        xp += i64::from(ibrahim_alliance_experience(game, from, to));
    }
    let common_enemy = game.players.iter().any(|(enemy, p)| {
        p.alive
            && p.kind == PlayerKind::Major
            && is_at_war(game, a.a, enemy)
            && is_at_war(game, a.b, enemy)
    });
    if common_enemy {
        let common_war_bonus = [first, second]
            .into_iter()
            .filter(|p| civilization::traits::has(rules, p, Trait::Enkidu))
            .count() as u32;
        xp += i64::from(common_war_bonus * 2 * RAW_POINT);
    }
    xp.clamp(0, i64::from(u32::MAX)) as u32
}

fn grant_stock_alliance_eurekas(rules: &Ruleset, game: &mut Game, alliance: &Alliance) {
    let mut partners = [alliance.a, alliance.b];
    partners.sort_unstable();
    let [a, b] = partners;
    for (recipient, donor) in [(a, b), (b, a)] {
        let to = game.players.get(recipient).unwrap();
        let from = game.players.get(donor).unwrap();
        let tech = definition_order::TECHNOLOGIES
            .iter()
            .copied()
            .filter(|&key| {
                rules.technologies.contains_key(key)
                    && (from.technologies.contains(key) || from.boosted_techs.contains(key))
                    && ResearchKind::Technology.can_receive_boost(to, key)
            })
            .max_by_key(|key| CRITICAL_ALLIANCE_TECHNOLOGIES.contains(key));
        if let Some(key) = tech {
            crate::research::grant_stock_alliance_eureka(rules, game, recipient, key)
                .expect("eligible stock Research Alliance Eureka");
        }
    }
}

pub(super) fn advance_alliances(rules: &Ruleset, game: &mut Game) {
    let keys: Vec<_> = game.systems.diplomacy.alliances.keys().copied().collect();
    let eureka_interval = research_alliance_eureka_interval(game);
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    for key in keys {
        let mut a = game.systems.diplomacy.alliances[&key].clone();
        if stock
            && [a.a, a.b].into_iter().any(|id| {
                game.players
                    .get(id)
                    .is_none_or(|p| p.kind != PlayerKind::Major)
            })
        {
            continue;
        }
        let active = a.active(game);
        let expires_this_round = stock
            && a.until == game.turn
            && a.partners_at_peace(game)
            && game
                .systems
                .diplomacy
                .stock_alliance_declarations
                .get(&key)
                .is_none_or(|declaration| {
                    a.until == stock_alliance_until(game, declaration.declared_turn())
                });
        if !active && !expires_this_round {
            if a.until > game.turn {
                a.until = game.turn;
                game.systems.diplomacy.alliances.insert(key, a);
            }
            continue;
        }
        let declared = stock
            .then(|| stock_alliance_declaration(game, key, &a))
            .flatten()
            .map(StockAllianceDeclaration::declared_turn);
        if declared == Some(game.turn) {
            continue;
        }
        let old = a.level_at(game);
        let points = if stock {
            stock_alliance_points(rules, game, &a)
        } else {
            authored_alliance_points(rules, game, &a)
        };
        a.experience = a.experience.saturating_add(points);
        let level = a.level_at(game);
        if old < 2 && level >= 2 {
            for p in [a.a, a.b] {
                crate::research_boosts::record(
                    game,
                    p,
                    crate::research_boosts::Event::Occurred(
                        crate::research_boosts::Historical::AllianceLevelTwo,
                    ),
                );
            }
        }
        if expires_this_round && !super::treaties::has_permanent_alliance(game, a.a, a.b) {
            super::treaties::end_stock_alliance_friendship(game, key);
        }
        if active && a.kind == AllianceKind::Research && level >= 2 {
            let due = if let Some(declared) = declared {
                (game.turn - declared).is_multiple_of(eureka_interval)
            } else {
                a.boost_elapsed = a.boost_elapsed.saturating_add(1);
                if a.boost_elapsed >= eureka_interval {
                    a.boost_elapsed = 0;
                    true
                } else {
                    false
                }
            };
            if due && stock {
                grant_stock_alliance_eurekas(rules, game, &a);
            } else if due {
                for (from, to) in [(a.a, a.b), (a.b, a.a)] {
                    let donor = game.players.get(from).unwrap();
                    let boosts: Vec<_> = donor
                        .technologies
                        .union(&donor.boosted_techs)
                        .filter(|t| {
                            rules.technologies.contains_key(*t)
                                && game.players.get(to).is_some_and(|p| {
                                    ResearchKind::Technology.can_receive_boost(p, t)
                                })
                        })
                        .cloned()
                        .collect();
                    if let Some(index) = game.rng.gameplay.below(boosts.len() as u32) {
                        crate::research::grant_boost(
                            rules,
                            game,
                            to,
                            &boosts[index as usize],
                            ResearchKind::Technology,
                        )
                        .expect("eligible research alliance Eureka");
                    }
                }
            }
        }
        if active && a.kind == AllianceKind::Cultural && level >= 2 {
            for (from, to) in [(a.a, a.b), (a.b, a.a)] {
                let origins: std::collections::BTreeSet<_> = game
                    .trade_routes
                    .iter()
                    .filter(|(_, r)| {
                        r.owner == from
                            && game
                                .cities
                                .get(r.destination)
                                .is_some_and(|c| c.owner == to)
                    })
                    .map(|(_, r)| r.origin)
                    .collect();
                for origin in origins {
                    let points: Vec<_> = game
                        .districts
                        .iter()
                        .filter(|(_, d)| {
                            d.city == origin && crate::production::district_operational(d)
                        })
                        .filter_map(|(_, d)| {
                            let base = match rules
                                .unique_content
                                .get(d.kind.as_str())
                                .and_then(|u| u.replaces.as_deref())
                            {
                                Some(replaced) => DistrictKind::from_key(replaced),
                                None => Some(d.kind),
                            };
                            match base {
                                Some(DistrictKind::Campus) => Some(Class::Scientist),
                                Some(DistrictKind::TheaterSquare) => Some(Class::Writer),
                                Some(DistrictKind::HolySite) => Some(Class::Prophet),
                                Some(DistrictKind::CommercialHub) => Some(Class::Merchant),
                                Some(DistrictKind::Harbor) => Some(Class::Admiral),
                                Some(DistrictKind::Encampment) => Some(Class::General),
                                Some(DistrictKind::IndustrialZone) => Some(Class::Engineer),
                                _ => None,
                            }
                        })
                        .collect();
                    let points: Vec<_> = points
                        .into_iter()
                        .flat_map(|p| {
                            if p == Class::Writer {
                                vec![Class::Writer, Class::Artist, Class::Musician]
                            } else {
                                vec![p]
                            }
                        })
                        .collect();
                    for p in points {
                        crate::culture::earn_person_points(rules, game, from, p, 100);
                    }
                }
            }
        }
        game.systems.diplomacy.alliances.insert(key, a);
    }
}
pub fn alliance_envoy_points(game: &Game, actor: PlayerId) -> i32 {
    game.systems
        .diplomacy
        .alliances
        .values()
        .filter(|a| a.active(game) && a.kind == AllianceKind::Economic && a.level_at(game) >= 2)
        .filter_map(|a| a.partner(actor))
        .map(|partner| {
            game.players
                .iter()
                .filter(|(id, p)| {
                    p.kind == PlayerKind::CityState && suzerain(game, *id) == Some(partner)
                })
                .count() as i32
        })
        .sum()
}
/// Religious Alliance immunity follows the founders of the current majorities.
pub fn alliance_blocks_religious_pressure(
    game: &Game,
    destination: CityId,
    religion: ReligionId,
) -> bool {
    let Some(city) = game.cities.get(destination) else {
        return false;
    };
    let Some(majority) = crate::religion::majority(city).filter(|&faith| faith != religion) else {
        return false;
    };
    let (Some(source), Some(recipient)) = (
        game.world.religions.get(religion),
        game.world.religions.get(majority),
    ) else {
        return false;
    };
    alliance_no_religious_pressure(game, source.founder, recipient.founder)
}

/// Level 3 Religious Alliance bonus reported in the pressure breakdown.
/// The passive settlement uses the current majority immunity rule independently.
pub fn alliance_religious_pressure_percent(
    game: &Game,
    actor: PlayerId,
    destination: CityId,
) -> i32 {
    let Some(city) = game.cities.get(destination) else {
        return 0;
    };
    let qualifies = game
        .systems
        .diplomacy
        .alliances
        .values()
        .filter(|a| a.active(game) && a.kind == AllianceKind::Religious && a.level_at(game) >= 3)
        .filter_map(|a| a.partner(actor))
        .filter_map(|p| game.players.get(p).and_then(|p| p.religion))
        .any(|r| city.religion_followers.get(&r).copied().unwrap_or(0) == 0);
    if qualifies { 20 } else { 0 }
}
