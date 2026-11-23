use super::*;
use crate::culture::Class;

const LEVEL_TWO_EXPERIENCE: u32 = 8000;
const LEVEL_THREE_EXPERIENCE: u32 = 24000;
const STANDARD_EUREKA_INTERVAL: u64 = 30;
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
    pub boost_elapsed: u32,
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
        self.until > game.turn
            && [self.a, self.b]
                .iter()
                .all(|&id| game.players.get(id).is_some_and(|p| p.alive))
            && !crate::systems::is_at_war(game, self.a, self.b)
    }
    pub fn level(&self) -> u8 {
        if self.experience >= LEVEL_THREE_EXPERIENCE {
            3
        } else if self.experience >= LEVEL_TWO_EXPERIENCE {
            2
        } else {
            1
        }
    }
    pub fn progress(&self, game: &Game) -> AllianceProgress {
        let active = self.active(game);
        let level = self.level();
        AllianceProgress {
            active,
            level,
            next_level_threshold: match level {
                1 => Some(LEVEL_TWO_EXPERIENCE),
                2 => Some(LEVEL_THREE_EXPERIENCE),
                _ => None,
            },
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
    fn grants_shared_visibility(&self) -> bool {
        self.kind == AllianceKind::Military && self.level() >= 2
    }
    fn shares_city_culture(&self) -> bool {
        self.kind == AllianceKind::Cultural && self.level() >= 3
    }
}

/// Eligible Research Alliance rounds per Eureka opportunity at the saved Game Speed.
pub fn research_alliance_eureka_interval(game: &Game) -> u32 {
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
        .map(|a| i64::from(a.level()))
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
            && a.level() >= 2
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
    if game.systems.diplomacy.alliances.values().any(|a| {
        a.active(game)
            && a.kind == AllianceKind::Research
            && a.level() >= 3
            && a.partner(actor)
                .and_then(|id| game.players.get(id))
                .is_some_and(|q| {
                    p.research.selected.as_deref().is_some_and(|t| {
                        q.technologies.contains(t) || q.research.selected.as_deref() == Some(t)
                    }) || q
                        .research
                        .selected
                        .as_deref()
                        .is_some_and(|t| p.technologies.contains(t))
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
            && a.level() >= 2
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
            && a.level() >= 3
            && a.partner(actor).is_some()
    })
}
pub fn alliance_shared_visibility(game: &Game, a: PlayerId, b: PlayerId) -> bool {
    alliance(game, a, b).is_some_and(Alliance::grants_shared_visibility)
}
pub(crate) fn alliances_sharing_visibility(
    game: &Game,
) -> impl Iterator<Item = (PlayerId, PlayerId)> + '_ {
    game.systems
        .diplomacy
        .alliances
        .values()
        .filter(|alliance| alliance.grants_shared_visibility() && alliance.active(game))
        .map(|alliance| (alliance.a, alliance.b))
}
pub fn alliance_shared_suzerain(game: &Game, actor: PlayerId, cs: PlayerId) -> bool {
    game.systems.diplomacy.alliances.values().any(|a| {
        a.active(game)
            && a.kind == AllianceKind::Economic
            && a.level() >= 3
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
            (alliance.shares_city_culture() && alliance.active(game)).then_some(partner)
        })
}

/// Compute the Level 3 share from supplied city subtotals in hundredths.
pub fn alliance_culture_sharing(
    game: &Game,
    actor: PlayerId,
    partner: PlayerId,
    city_culture: i32,
    city_tourism: i32,
) -> (i32, i32) {
    if alliance(game, actor, partner).is_some_and(Alliance::shares_city_culture) {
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
        .filter(|a| a.active(game) && a.kind == AllianceKind::Religious && a.level() >= 3)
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
pub(super) fn advance_alliances(rules: &Ruleset, game: &mut Game) {
    let keys: Vec<_> = game.systems.diplomacy.alliances.keys().copied().collect();
    let eureka_interval = research_alliance_eureka_interval(game);
    for key in keys {
        let mut a = game.systems.diplomacy.alliances[&key].clone();
        if !a.active(game) {
            if a.until > game.turn {
                a.until = game.turn;
                game.systems.diplomacy.alliances.insert(key, a);
            }
            continue;
        }
        let old = a.level();
        let mut xp = 100;
        for (from, to) in [(a.a, a.b), (a.b, a.a)] {
            if game.trade_routes.iter().any(|(_, r)| {
                r.owner == from
                    && game
                        .cities
                        .get(r.destination)
                        .is_some_and(|c| c.owner == to)
            }) {
                xp += 25
                    * crate::civilization::complete::alliance_experience_percent(game, a.a, a.b)
                    / 100;
            }
            xp += crate::ordinary_content::alliance_points_per_turn(rules, game, from);
            xp += crate::government::abilities(rules, game, from).map_or(0, |a| a.alliance_points);
        }
        xp += crate::civilization::complete::alliance_common_war_experience(rules, game, a.a, a.b)
            as i32;
        xp += (ibrahim_alliance_experience(game, a.a, a.b)
            + ibrahim_alliance_experience(game, a.b, a.a)) as i32;
        a.experience = a.experience.saturating_add(xp as u32);
        let level = a.level();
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
        if a.kind == AllianceKind::Research && level >= 2 {
            a.boost_elapsed = a.boost_elapsed.saturating_add(1);
            if a.boost_elapsed >= eureka_interval {
                a.boost_elapsed = 0;
                for (from, to) in [(a.a, a.b), (a.b, a.a)] {
                    let donor = game.players.get(from).unwrap();
                    let boosts: Vec<_> = donor
                        .technologies
                        .union(&donor.boosted_techs)
                        .filter(|t| {
                            rules.technologies.contains_key(*t)
                                && game.players.get(to).is_some_and(|p| {
                                    crate::research::ResearchKind::Technology
                                        .can_receive_boost(p, t)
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
                            crate::research::ResearchKind::Technology,
                        )
                        .expect("eligible research alliance Eureka");
                    }
                }
            }
        }
        if a.kind == AllianceKind::Cultural && level >= 2 {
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
                            match rules
                                .unique_content
                                .get(d.kind.as_str())
                                .and_then(|u| u.replaces.as_deref())
                                .unwrap_or(&d.kind)
                            {
                                "campus" => Some(Class::Scientist),
                                "theater_square" => Some(Class::Writer),
                                "holy_site" => Some(Class::Prophet),
                                "commercial_hub" => Some(Class::Merchant),
                                "harbor" => Some(Class::Admiral),
                                "encampment" => Some(Class::General),
                                "industrial_zone" => Some(Class::Engineer),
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
        .filter(|a| a.active(game) && a.kind == AllianceKind::Economic && a.level() >= 2)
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
        .filter(|a| a.active(game) && a.kind == AllianceKind::Religious && a.level() >= 3)
        .filter_map(|a| a.partner(actor))
        .filter_map(|p| game.players.get(p).and_then(|p| p.religion))
        .any(|r| city.religion_followers.get(&r).copied().unwrap_or(0) == 0);
    if qualifies { 20 } else { 0 }
}
