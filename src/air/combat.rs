//! Public-documentation-inspired air encounters. No policies are selected here.
use super::{
    decision::{Facts, ObservedUnit},
    *,
};
use crate::tactics::{AttackMethod, CombatContext, Experience};

fn protected_patrol(game: &Game, plot: PlotId) -> bool {
    game.units
        .iter()
        .any(|(_, u)| u.plot == plot && crate::fortifications::protects(game, u.owner, plot))
}
pub fn direct_target_allowed(
    rules: &Ruleset,
    game: &Game,
    attacker: UnitId,
    target: UnitId,
    mode: crate::rules::AttackMode,
) -> bool {
    let Some(v) = game.units.get(target) else {
        return false;
    };
    if crate::fortifications::protects(game, v.owner, v.plot) {
        return false;
    }
    if rules.units[v.kind.as_str()].domain != Domain::Air {
        return true;
    }
    let Some(u) = game.units.get(attacker) else {
        return false;
    };
    let d = &rules.units[u.kind.as_str()];
    d.domain != Domain::Air
        && mode != crate::rules::AttackMode::Melee
        && d.attack_modes.contains(&mode)
        && ranged_target_allowed(rules, game, target)
}
pub fn ranged_target_allowed(rules: &Ruleset, game: &Game, target: UnitId) -> bool {
    let Some(v) = game.units.get(target) else {
        return false;
    };
    !crate::fortifications::protects(game, v.owner, v.plot)
        && (rules.units[v.kind.as_str()].domain != Domain::Air
            || (game
                .systems
                .air
                .aircraft
                .get(&target)
                .is_some_and(|a| a.patrol.is_some())
                && !protected_patrol(game, v.plot)))
}

pub(super) fn strike_target_allowed(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    attacker: UnitId,
    target: UnitId,
) -> bool {
    let Some(v) = game.units.get(target) else {
        return false;
    };
    if crate::fortifications::protects(game, v.owner, v.plot) {
        return false;
    }
    let fighter =
        rules.units[game.units.get(attacker).unwrap().kind.as_str()].class == UnitClass::AirFighter;
    let d = &rules.units[v.kind.as_str()];
    if matches!(d.class, UnitClass::Civilian | UnitClass::Religious) {
        return false;
    }
    if d.domain == Domain::Air {
        return fighter
            && game
                .systems
                .air
                .aircraft
                .get(&target)
                .is_some_and(|a| a.patrol.is_some())
            && !protected_patrol(game, v.plot);
    }
    // Visible patrols are the fighter's target; concealed units cannot affect admission.
    !fighter
        || !game.systems.air.aircraft.iter().any(|(id, a)| {
            a.patrol == Some(v.plot)
                && game.units.get(*id).is_some_and(|u| u.owner == v.owner)
                && crate::visibility::unit_visible(rules, game, actor, *id)
        })
}
/// Disclosed strike admission for one owned aircraft.
pub(super) struct StrikeQuery<'a, 'r> {
    rules: &'r Ruleset,
    facts: Facts<'a>,
    attacker: &'a Unit,
    range: u32,
    fighter: bool,
}

impl<'a, 'r> StrikeQuery<'a, 'r> {
    pub fn new(rules: &'r Ruleset, facts: Facts<'a>, id: UnitId) -> Option<Self> {
        let attacker = facts.owned_unit(id)?;
        let definition = rules.units.get(attacker.kind.as_str())?;
        (attacker.hp > 0
            && !attacker.movement.is_empty()
            && attacker.attacks_remaining > 0
            && facts.aircraft(id).is_some())
        .then(|| Self {
            rules,
            facts,
            attacker,
            range: facts.range(rules, id, definition.range),
            fighter: definition.class == UnitClass::AirFighter,
        })
    }

    pub fn allows(&self, target: Target) -> bool {
        match target {
            Target::Unit(id) => self
                .facts
                .observed_unit(self.rules, id)
                .is_some_and(|unit| {
                    self.reaches_enemy(unit.owner, unit.plot) && self.unit_allowed(unit)
                }),
            Target::City(id) => self
                .facts
                .visible_city(id)
                .is_some_and(|(owner, plot)| self.reaches_enemy(owner, plot)),
            Target::District(id) => self
                .facts
                .visible_fortified_site(id)
                .is_some_and(|(owner, plot)| self.reaches_enemy(owner, plot)),
        }
    }

    pub fn commands(&self, unit: UnitId) -> impl Iterator<Item = Command> + '_ {
        let (start, end) = self.facts.range_rows(self.attacker.plot, self.range);
        self.facts
            .foreign_targets(start, end)
            .into_iter()
            .filter_map(move |target| {
                self.allows(target)
                    .then_some(Command::Strike { unit, target })
            })
    }

    fn reaches_enemy(&self, owner: PlayerId, plot: PlotId) -> bool {
        self.facts.at_war(owner)
            && self
                .facts
                .distance(self.attacker.plot, plot)
                .is_some_and(|d| d <= self.range)
    }

    fn unit_allowed(&self, target: ObservedUnit<'_>) -> bool {
        let Some(definition) = self.rules.units.get(target.kind) else {
            return false;
        };
        if matches!(definition.class, UnitClass::Civilian | UnitClass::Religious)
            || self.protected(target.owner, target.plot)
            || definition.class == UnitClass::Support && !self.support_allowed(target)
        {
            return false;
        }
        if definition.domain == Domain::Air {
            self.fighter
                && target.patrolling
                && !self.facts.any_unit_at(self.rules, target.plot, |_, other| {
                    self.protected(other.owner, target.plot)
                })
        } else {
            !self.fighter
                || !self.facts.any_unit_at(self.rules, target.plot, |_, other| {
                    other.owner == target.owner && other.patrolling
                })
        }
    }

    fn protected(&self, owner: PlayerId, plot: PlotId) -> bool {
        self.facts.visible_plots().contains(&plot)
            && crate::fortifications::protects(self.facts.game, owner, plot)
    }

    fn support_allowed(&self, target: ObservedUnit<'_>) -> bool {
        if matches!(
            self.rules.units[self.attacker.kind.as_str()].class,
            UnitClass::AirFighter | UnitClass::AirBomber
        ) {
            return true;
        }
        let mut guards = Vec::new();
        self.facts.any_unit_at(self.rules, target.plot, |_, guard| {
            if guard.owner == target.owner {
                guards.push((guard.kind, guard.embarked));
            }
            false
        });
        crate::tactics::support_attack_allowed_disclosed(
            self.rules,
            self.attacker,
            (target.kind, target.embarked),
            || {
                crate::bridges::disclosed_deck(
                    self.rules,
                    self.facts.visible_tile(target.plot),
                    self.facts.game.world.wonder_sites.get(&target.plot),
                )
            },
            guards.into_iter(),
        )
    }
}
/// AA strength shared by direct strike defense and automatic interception.
fn aa_base(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let u = game.units.get(id).unwrap();
    let base = aa_strength(rules, u);
    if base == 0 {
        return 0;
    }
    let base = if crate::tactics::gdr_upgrade(rules, game, id, "advanced_ai") {
        130
    } else {
        base
    };
    base + crate::tactics::formation_anti_air_bonus(game, id)
        + crate::diplomacy::anti_air_bonus(game, u.owner, u.plot)
}
fn fighter_on_patrol(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> bool {
    rules.units[unit.kind.as_str()].class == UnitClass::AirFighter
        && game
            .systems
            .air
            .aircraft
            .get(&id)
            .is_some_and(|a| a.patrol.is_some())
}

fn adjacent_support(
    game: &Game,
    defender: UnitId,
    target: PlotId,
    can_support: impl Fn(UnitId, &Unit) -> bool,
) -> i32 {
    let owner = game.units.get(defender).unwrap().owner;
    5 * game
        .units
        .iter()
        .filter(|(id, u)| {
            *id != defender
                && u.owner == owner
                && u.hp > 0
                && game.board.distance(u.plot, target) == Some(1)
                && can_support(*id, u)
        })
        .count() as i32
}

/// Even units that cannot fight while embarked can contribute AA support.
fn aa_support(rules: &Ruleset, game: &Game, defender: UnitId, target: PlotId) -> i32 {
    adjacent_support(game, defender, target, |_, unit| {
        aa_strength(rules, unit) > 0
    })
}

pub(super) fn missile_defense(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: PlotId,
    launcher: Launcher,
) -> Option<i32> {
    let submarine = matches!(launcher, Launcher::NuclearSubmarine(_));
    game.units
        .iter()
        .filter(|(_, u)| {
            u.hp > 0
                && can_intercept_with_aa(rules, u)
                && crate::systems::is_at_war(game, actor, u.owner)
                && game.board.distance(u.plot, target).is_some_and(|d| d <= 1)
                && !(submarine && matches!(u.kind.as_str(), "anti_air_gun" | "battleship"))
        })
        .map(|(id, _)| aa_base(rules, game, id) + aa_support(rules, game, id, target))
        .max()
}

pub(super) fn strike_defense(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let unit = game.units.get(id).unwrap();
    let definition = &rules.units[unit.kind.as_str()];
    if can_intercept_with_aa(rules, unit) {
        return aa_base(rules, game, id) + aa_support(rules, game, id, unit.plot);
    }
    let defense = crate::query::unit_defensive_strength(rules, game, id).unwrap();
    if unit.embarked && definition.domain == Domain::Land {
        defense
    } else {
        defense.max(10)
    }
}

fn can_intercept_with_aa(rules: &Ruleset, unit: &Unit) -> bool {
    (!unit.embarked || rules.units[unit.kind.as_str()].can_fight_while_embarked)
        && aa_strength(rules, unit) > 0
}

pub(super) fn diplomatic_strength(game: &Game, owner: PlayerId, opponent: PlayerId) -> i32 {
    crate::diplomacy::visibility_combat_bonus(game, owner, opponent)
        + crate::diplomacy::alliance_combat_bonus(game, owner, opponent)
}

fn strength(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    opponent: UnitId,
    method: AttackMethod,
    attacking: bool,
    aa: bool,
) -> i32 {
    let u = game.units.get(id).unwrap();
    let v = game.units.get(opponent).unwrap();
    let base = if aa {
        aa_base(rules, game, id)
    } else {
        crate::query::unit_stats(rules, game, id)
            .unwrap()
            .melee
            .max(10)
    };
    base + crate::civilization::enkidu::strength(rules, game, u.owner, v.owner)
        + diplomatic_strength(game, u.owner, v.owner)
        + crate::tactics::combat_modifier(
            rules,
            game,
            id,
            &CombatContext {
                opponent: Some(crate::engine::AttackTarget::Unit(opponent)),
                attacking,
                method,
                from: u.plot,
                to: v.plot,
            },
        )
        + if !aa && method == AttackMethod::AntiAir {
            crate::tactics::anti_air_defense_bonus(game, id)
        } else {
            0
        }
}
fn xp(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    shared: Option<crate::civilization::enkidu::Recipient>,
    context: Experience,
) {
    if !game
        .units
        .get(id)
        .is_some_and(|u| u.hp > 0 && rules.units[u.kind.as_str()].class != UnitClass::Support)
    {
        return;
    }
    let gain = crate::tactics::experience_gain(rules, game, id, context);
    let shared_gain = shared.map_or(0, |r| {
        crate::tactics::shared_experience_gain(rules, game, r.unit, context)
    });
    crate::tactics::award_experience(game, id, gain);
    crate::civilization::enkidu::share_xp(game, shared, shared_gain);
}
struct Encounter {
    attacker: UnitId,
    defender: UnitId,
    attack: i32,
    defense: i32,
    fighter: bool,
    initiated: bool,
    // An interceptor can kill the striking aircraft before the main attack resolves.
    main_combatants: Option<(UnitId, UnitId)>,
}
/// Damage is simultaneous; immutable killer facts survive reciprocal defeat.
fn encounter(rules: &Ruleset, game: &mut Game, encounter: Encounter, trace: &mut Vec<String>) {
    let Encounter {
        attacker,
        defender,
        attack,
        defense,
        fighter,
        initiated,
        main_combatants,
    } = encounter;
    let a = game.units.get(attacker).unwrap().clone();
    let d = game.units.get(defender).unwrap().clone();
    let ak = crate::engine::defeat::Killer::unit(game, attacker);
    let dk = crate::engine::defeat::Killer::unit(game, defender);
    let roll = roll_damage_base(&mut game.rng.gameplay);
    let damage = CombatDamageRoll::from_strengths(attack, defense, roll).against_unit();
    let retaliation = if fighter {
        let roll = roll_damage_base(&mut game.rng.gameplay);
        CombatDamageRoll::from_strengths(defense, attack, roll).against_unit()
    } else {
        0
    };
    let shared_a = crate::civilization::enkidu::recipient(rules, game, attacker, d.owner);
    let shared_d = crate::civilization::enkidu::recipient(rules, game, defender, a.owner);
    mark_patrol_combat(game, defender);
    if fighter {
        mark_patrol_combat(game, attacker);
    }
    game.units.get_mut(defender).unwrap().hp -= damage;
    game.units.get_mut(attacker).unwrap().hp -= retaliation;
    let killed_d = d.hp <= damage;
    let killed_a = a.hp <= retaliation;
    crate::diplomacy::record_battle(
        rules,
        game,
        a.owner,
        d.owner,
        crate::diplomacy::BattleLocation::Plot(d.plot),
        killed_a,
        killed_d,
    );
    if fighter {
        let attack_strength = crate::tactics::unit_experience_strength(
            game,
            attacker,
            &a,
            &rules.units[a.kind.as_str()],
            AttackMethod::Melee,
        );
        let defense_strength = crate::tactics::unit_experience_strength(
            game,
            defender,
            &d,
            &rules.units[d.kind.as_str()],
            AttackMethod::Melee,
        );
        xp(
            rules,
            game,
            attacker,
            shared_a,
            Experience::Unit {
                own_strength: attack_strength,
                enemy_strength: defense_strength,
                ranged: false,
                initiated,
                defeated_enemy: initiated && killed_d,
                opponent: game.players.get(d.owner).unwrap().kind,
            },
        );
        if initiated {
            xp(
                rules,
                game,
                defender,
                shared_d,
                Experience::Unit {
                    own_strength: defense_strength,
                    enemy_strength: attack_strength,
                    ranged: false,
                    initiated: false,
                    defeated_enemy: false,
                    opponent: game.players.get(a.owner).unwrap().kind,
                },
            );
        }
    }
    if let Some((attacker, defender)) = main_combatants {
        crate::npc::on_unit_combat(game, attacker, defender);
    }
    for (id, killer, killed, owner, kind) in [
        (defender, &ak, killed_d, a.owner, &a.kind),
        (attacker, &dk, killed_a, d.owner, &d.kind),
    ] {
        if killed
            && crate::engine::defeat::resolve(rules, game, id, killer, trace)
            && rules.units[kind.as_str()].class == UnitClass::AirFighter
        {
            research_boosts::record(
                game,
                owner,
                ResearchEvent::Occurred(Historical::FighterKill),
            );
        }
    }
}
pub(super) fn dogfight(
    rules: &Ruleset,
    game: &mut Game,
    attacker: UnitId,
    defender: UnitId,
    initiated: bool,
    trace: &mut Vec<String>,
) {
    if !game.units.contains(defender) {
        return;
    }
    let owner = game.units.get(defender).unwrap().owner;
    research_boosts::record(
        game,
        owner,
        ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
    );
    let attack = strength(
        rules,
        game,
        attacker,
        defender,
        AttackMethod::AirInterception,
        true,
        false,
    );
    let defense = strength(
        rules,
        game,
        defender,
        attacker,
        AttackMethod::AirInterception,
        false,
        false,
    );
    let defense = defense
        + adjacent_support(
            game,
            defender,
            game.units.get(defender).unwrap().plot,
            |id, unit| fighter_on_patrol(rules, game, id, unit),
        );
    encounter(
        rules,
        game,
        Encounter {
            attacker,
            defender,
            attack,
            defense,
            fighter: true,
            initiated,
            main_combatants: Some((attacker, defender)),
        },
        trace,
    );
}
#[derive(Default)]
pub(super) struct Interception {
    pub fighter: bool,
}
/// Ground AA ranks with support. Fighters rank by encounter strength and
/// receive support after selection. Both break ties by stable ID.
pub(super) fn intercept(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    attacker: UnitId,
    plot: PlotId,
    main_target: Option<UnitId>,
    trace: &mut Vec<String>,
) -> Interception {
    let mut result = Interception::default();
    let excluded = main_target.filter(|&id| {
        game.units
            .get(id)
            .is_some_and(|unit| rules.units[unit.kind.as_str()].domain == Domain::Air)
    });
    for fighter in [false, true] {
        if !game.units.contains(attacker) {
            break;
        }
        let method = if fighter {
            AttackMethod::AirInterception
        } else {
            AttackMethod::AntiAir
        };
        let mut candidates = Vec::new();
        for (id, u) in game.units.iter() {
            if id == attacker
                || Some(id) == excluded
                || u.hp <= 0
                || u.owner == actor
                || (fighter && !crate::systems::is_at_war(game, actor, u.owner))
                || !game.board.distance(u.plot, plot).is_some_and(|n| n <= 1)
            {
                continue;
            }
            if if fighter {
                fighter_on_patrol(rules, game, id, u)
            } else {
                can_intercept_with_aa(rules, u)
            } {
                let encounter_strength =
                    strength(rules, game, id, attacker, method, true, !fighter);
                let ranking_strength = if fighter {
                    encounter_strength
                } else {
                    encounter_strength + aa_support(rules, game, id, plot)
                };
                candidates.push((id, ranking_strength));
            }
        }
        let Some((id, ranking_strength)) = candidates
            .iter()
            .copied()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        else {
            continue;
        };
        let defense = strength(rules, game, attacker, id, method, false, false);
        let mut attack = ranking_strength;
        if fighter {
            result.fighter = true;
            let owner = game.units.get(id).unwrap().owner;
            attack += 5 * candidates
                .iter()
                .filter(|&&(other, _)| other != id && game.units.get(other).unwrap().owner == owner)
                .count() as i32;
            research_boosts::record(
                game,
                owner,
                ResearchEvent::Occurred(Historical::AircraftUsedInCombat),
            );
        }
        encounter(
            rules,
            game,
            Encounter {
                attacker: id,
                defender: attacker,
                attack,
                defense,
                fighter,
                initiated: false,
                main_combatants: main_target.map(|target| (attacker, target)),
            },
            trace,
        );
    }
    result
}
