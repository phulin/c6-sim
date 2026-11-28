//! Owner activation for ordinary land City-State City Assault operations.

use super::{
    city_state_assault::{self, AssaultSite, AssaultStage, AssaultTeam, CityAssault},
    city_state_assault_activation::refreshed_enemy_team_strength,
    city_state_assault_approach::{self, ApproachReason, ApproachTeam},
    city_state_assault_approach_orders,
    city_state_assault_attack_assignment::{
        AttackAssignment, AttackCityTarget, AttackForecast, AttackOrigin, AttackTeam, AttackUnit,
        assign_attacks,
    },
    city_state_assault_attack_orders::{self, AttackOrder, AttackOrderBlocker, MeleeReachability},
    city_state_assault_evaluation::AssaultCandidate,
    city_state_assault_recruitment::{self, AssaultStrength},
    city_state_assault_trade,
};
use crate::{
    Command,
    content::STOCK_RULESET_ID,
    engine::city_attack_forecast,
    fortifications::{self, FortifiedSiteId},
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Phase, PlayerKind, Unit},
    query::{self, movement::observed::Facts},
    rules::{Domain, FormationClass, Ruleset, UnitDef},
};
use std::collections::BTreeSet;

fn ordinary_land_combat(unit: &Unit, definition: &UnitDef) -> bool {
    !unit.embarked
        && definition.domain == Domain::Land
        && definition.formation_class() == FormationClass::LandCombat
        && !definition.attack_modes.is_empty()
}

fn supported(rules: &Ruleset, game: &Game, owner: PlayerId, assault: &CityAssault) -> bool {
    rules.id == STOCK_RULESET_ID
        && game.ruleset_id == STOCK_RULESET_ID
        && game
            .players
            .get(owner)
            .is_some_and(|player| player.alive && player.kind == PlayerKind::CityState)
        && assault.naval_members.as_ref().is_none_or(Vec::is_empty)
        && fortifications::capacity(rules, game, assault.target.city) == 0
        && assault.land_members.iter().all(|&id| {
            game.units.get(id).is_some_and(|unit| {
                unit.owner == owner
                    && unit.hp > 0
                    && rules
                        .units
                        .get_kind(&unit.kind)
                        .is_some_and(|definition| ordinary_land_combat(unit, definition))
            })
        })
}

pub(crate) fn controlled_land_members<'a>(
    rules: &Ruleset,
    game: &'a Game,
    owner: PlayerId,
) -> &'a [UnitId] {
    game.systems
        .npc
        .city_state_assaults
        .active(owner)
        .filter(|assault| supported(rules, game, owner, assault))
        .map_or(&[], |assault| assault.land_members.as_slice())
}

pub(crate) struct AssaultActivation {
    strength: AssaultStrength,
    possible_backup: bool,
}

pub(crate) fn possible_backup(
    game: &Game,
    owner: PlayerId,
    candidate: Option<AssaultCandidate>,
) -> bool {
    let Some((enemy, city, rally)) = game
        .systems
        .npc
        .city_state_assaults
        .active(owner)
        .map(|assault| (assault.enemy, assault.target.city, assault.rally.city))
        .or_else(|| {
            candidate
                .map(|candidate| (candidate.enemy, candidate.target_city, candidate.rally_city))
        })
    else {
        return false;
    };
    game.systems
        .npc
        .city_state_assault_knowledge
        .known_cities(owner)
        .iter()
        .any(|known| {
            known.owner == enemy
                && known.city != city
                && city_state_assault_trade::has_connection(game, rally, known.city)
                && AssaultSite {
                    city: known.city,
                    plot: known.center,
                }
                .is_owned_city(game, enemy)
        })
}

pub(crate) fn read_activation(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    possible_backup: bool,
) -> Option<AssaultActivation> {
    let assault = game.systems.npc.city_state_assaults.active(owner)?;
    let trained = |player| {
        game.systems
            .tactics
            .strongest_melee
            .get(&player)
            .copied()
            .unwrap_or_default()
    };
    let strength = AssaultStrength {
        target: refreshed_enemy_team_strength(
            rules,
            game,
            owner,
            assault.enemy,
            assault.target.plot,
        )
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        owner_trained_melee: trained(owner),
        enemy_trained_melee: trained(assault.enemy),
    };
    Some(AssaultActivation {
        strength,
        possible_backup,
    })
}

pub(crate) fn run_behavior(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    snapshot: Option<AssaultActivation>,
    mut execute: impl FnMut(&mut Game, Command, bool) -> bool,
) -> Result<(), &'static str> {
    let Some(assault) = game.systems.npc.city_state_assaults.active(owner) else {
        return Ok(());
    };
    if game.phase != Phase::Decisions || game.active_player != owner {
        return Ok(());
    }
    let AssaultActivation {
        strength,
        possible_backup,
    } = snapshot.ok_or("the operation's target strength is unavailable")?;
    let target = assault.target;
    let enemy = assault.enemy;
    let stage = assault.stage;
    let rally = assault.rally;
    let known_cities = game
        .systems
        .npc
        .city_state_assault_knowledge
        .known_cities(owner);
    let target_known = known_cities
        .iter()
        .any(|city| city.center == target.plot && city.city == target.city);
    if !target_known
        || game
            .board
            .get(target.plot)
            .is_none_or(|tile| tile.city != Some(target.city))
    {
        if possible_backup {
            return Err("selecting a backup City Assault target is unavailable");
        }
        city_state_assault::retire(game, owner);
        return Ok(());
    }
    if !supported(rules, game, owner, assault) {
        return Err("this operation requires a naval, walled-city, or specialized unit controller");
    }
    if !target.is_owned_city(game, enemy) {
        return Err("the remembered target now belongs to a different player");
    }
    let status = city_state_assault_recruitment::team_status(rules, game, owner, strength)
        .map_err(|_| "the operation's roster is unavailable")?;
    let score = status.land.readiness_score;
    let ready = status.land.ready;
    if below_failure_threshold(score) {
        if possible_backup {
            return Err("selecting a backup City Assault target is unavailable");
        }
        city_state_assault::retire(game, owner);
        return Ok(());
    }
    let mut rally_members = None;
    if stage == AssaultStage::Preparing {
        let recruits = if ready {
            Vec::new()
        } else {
            recruit_land(rules, game, owner, strength)
                .map_err(|_| "the operation cannot update its roster")?
        };
        let arrived = city_state_assault_approach::evaluate_rally(game, owner, &recruits)
            .ok_or("the City Assault rally is unavailable")?;
        let status = city_state_assault_recruitment::team_status(rules, game, owner, strength)
            .map_err(|_| "the operation's roster is unavailable")?;
        let ready = status.land.ready;
        let members = status.land.members.to_vec();
        if !ready || !arrived {
            city_state_assault_approach_orders::execute_move(
                rules,
                game,
                owner,
                rally.plot,
                &members,
                &[],
                false,
                |game, command| execute(game, command, false),
            );
            return if ready {
                Ok(())
            } else {
                Err(
                    "the land team has not met its requirements and City Training procurement is unavailable",
                )
            };
        }
        rally_members = Some(members);
        city_state_assault::set_stage(game, owner, AssaultStage::Approach);
    }

    let status = city_state_assault_recruitment::team_status(rules, game, owner, strength)
        .map_err(|_| "the operation's roster is unavailable")?;
    let score = status.land.readiness_score;
    let mut new_units = Vec::new();
    if stage != AssaultStage::Assault {
        if below_failure_threshold(score) {
            if let Some(members) = rally_members {
                city_state_assault_approach_orders::execute_move(
                    rules,
                    game,
                    owner,
                    rally.plot,
                    &members,
                    &[],
                    true,
                    |game, command| execute(game, command, false),
                );
            }
            city_state_assault::retire(game, owner);
            return Ok(());
        }
        if !status.land.full_strength {
            new_units = recruit_land(rules, game, owner, strength)
                .map_err(|_| "the operation cannot update its roster")?;
        }
    }
    let status = city_state_assault_recruitment::team_status(rules, game, owner, strength)
        .map_err(|_| "the operation's roster is unavailable")?;
    let ready = status.land.ready;
    let score = status.land.readiness_score;
    let members = status.land.members.to_vec();
    let decision = if stage == AssaultStage::Assault {
        None
    } else {
        Some(
            city_state_assault_approach::evaluate(
                rules,
                game,
                owner,
                &[ApproachTeam {
                    slot: AssaultTeam::Land,
                    ready,
                    eligible: &members,
                    new_units: &new_units,
                }],
            )
            .ok_or("the operation cannot evaluate its approach")?,
        )
    };
    let attacks = decision.is_none_or(|decision| {
        matches!(
            decision.reason,
            ApproachReason::Actual | ApproachReason::Predicted { .. }
        )
    });
    let at_attack_point = members.iter().any(|&id| {
        game.units
            .get(id)
            .is_some_and(|unit| unit.plot == target.plot)
    });
    let multiple_targets = attacks && other_known_targets(game, owner, target);
    let inputs = if attacks && !multiple_targets {
        cache_attacks(rules, facts(game, owner), target, &members)
    } else {
        Vec::new()
    };
    let alpha = attacks && enough_garrison_damage(rules, facts(game, owner), target, &inputs);
    if let Some(members) = rally_members {
        city_state_assault_approach_orders::execute_move(
            rules,
            game,
            owner,
            rally.plot,
            &members,
            &[],
            true,
            |game, command| execute(game, command, false),
        );
    }
    if let Some(decision) = decision {
        city_state_assault_approach_orders::execute(
            rules,
            game,
            owner,
            decision,
            ready,
            |game, command| execute(game, command, false),
        );
        if decision.reason == ApproachReason::Deadline {
            city_state_assault::retire(game, owner);
        }
    }
    if !attacks {
        return Ok(());
    }
    if below_failure_threshold(score) {
        city_state_assault::retire(game, owner);
        return Ok(());
    }
    if members.is_empty() {
        city_state_assault::retire(game, owner);
        return Ok(());
    }
    if multiple_targets {
        return Err("several known enemy combat districts are near the target");
    }
    let mut blocked_order = false;
    let mut missing_melee_reachability = false;
    for _ in 0..(1 + usize::from(alpha)) {
        let assignments = attack_assignments(rules, facts(game, owner), target, &inputs);
        let blockers = city_state_assault_attack_orders::execute(
            rules,
            game,
            owner,
            enemy,
            &assignments,
            |id, plot| {
                if plot != target.plot {
                    return None;
                }
                inputs
                    .iter()
                    .find(|input| input.unit == id)
                    .and_then(|input| input.melee_reachability)
            },
            |game, order| {
                execute(
                    game,
                    order.command(),
                    matches!(order, AttackOrder::FinalMoveTo { .. }),
                )
            },
        );
        blocked_order |= !blockers.is_empty();
        missing_melee_reachability |= blockers
            .iter()
            .any(|blocker| matches!(blocker, AttackOrderBlocker::MissingMeleeReachability(_)));
    }
    if let Some(assault) = game.systems.npc.city_state_assaults.active(owner) {
        let remaining_team = assault.land_members.clone();
        city_state_assault_approach_orders::execute_move(
            rules,
            game,
            owner,
            target.plot,
            &remaining_team,
            &[],
            ready && at_attack_point,
            |game, command| execute(game, command, false),
        );
    }
    if missing_melee_reachability {
        Err("the Attack City assignment's Move To reachability cache is unavailable")
    } else if blocked_order {
        Err("an Attack City assignment requires an unsupported staging or attack order")
    } else {
        Ok(())
    }
}

fn below_failure_threshold(score: i64) -> bool {
    // Each stock Failure amount is at most -5, so its advantage cancels the
    // target strength. Equality meets the resulting zero threshold.
    score < 0
}

fn facts(game: &Game, owner: PlayerId) -> Facts<'_> {
    Facts {
        game,
        actor: owner,
        player: game.players.get(owner).unwrap(),
    }
}

fn recruit_land(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    strength: AssaultStrength,
) -> Result<Vec<UnitId>, city_state_assault_recruitment::AssaultRecruitmentError> {
    let player = game.players.get(owner).unwrap();
    let eligible: BTreeSet<_> = game
        .units
        .ids_for_owner_in_slot_order(owner)
        .filter(|&id| {
            let Some(unit) = game.units.get(id) else {
                return false;
            };
            rules.units.get_kind(&unit.kind).is_some_and(|definition| {
                ordinary_land_combat(unit, definition)
                    && !crate::unit_economy::hard_obsolete(player, definition)
            })
        })
        .collect();
    city_state_assault_recruitment::recruit_free_units(
        rules,
        game,
        owner,
        &[AssaultTeam::Land],
        strength,
        |id, _, _| eligible.contains(&id),
    )
}

fn other_known_targets(game: &Game, owner: PlayerId, target: AssaultSite) -> bool {
    let close = |plot| {
        plot != target.plot
            && game
                .players
                .get(owner)
                .is_some_and(|player| player.discovered.contains(&plot))
            && game
                .board
                .distance(target.plot, plot)
                .is_some_and(|distance| distance < 4)
    };
    game.systems
        .npc
        .city_state_assault_knowledge
        .known_cities(owner)
        .iter()
        .filter(|known| query::at_war(game, owner, known.owner))
        .any(|known| {
            close(known.center)
                || known
                    .defensive_districts
                    .iter()
                    .any(|district| close(district.plot))
        })
}

struct CachedAttackInputs {
    unit: UnitId,
    forecast: AttackForecast,
    origins: Vec<AttackOrigin>,
    melee_reachability: Option<MeleeReachability>,
}

/// Snapshot forecasts, attack origins and exact melee reachability before the operation moves.
fn cache_attacks(
    rules: &Ruleset,
    facts: Facts<'_>,
    target: AssaultSite,
    members: &[UnitId],
) -> Vec<CachedAttackInputs> {
    members
        .iter()
        .filter_map(|&id| {
            let origins =
                crate::unit_orders::stock_attack_origins(rules, facts, id, &[target.plot])?
                    .targets
                    .into_iter()
                    .find(|entry| entry.target == target.plot)?
                    .origins;
            if origins.is_empty() {
                return None;
            }
            let forecast = city_attack_forecast(rules, facts.game, id, target.city).ok()?;
            Some(CachedAttackInputs {
                unit: id,
                melee_reachability: city_state_assault_attack_orders::cache_melee_reachability(
                    rules,
                    facts,
                    id,
                    target.plot,
                ),
                forecast: AttackForecast {
                    mode: forecast.mode,
                    garrison_damage: forecast.target_damage.max(0) as u32,
                    outer_defense_damage: 0,
                    self_damage: forecast.self_damage.max(0) as u32,
                    reverse_attack_damage: forecast.reverse_strike_damage.max(0) as u32,
                },
                origins: origins
                    .into_iter()
                    .map(|origin| AttackOrigin {
                        plot: origin.plot,
                        turns: origin.turns,
                    })
                    .collect(),
            })
        })
        .collect()
}

fn enough_garrison_damage(
    rules: &Ruleset,
    facts: Facts<'_>,
    target: AssaultSite,
    inputs: &[CachedAttackInputs],
) -> bool {
    let game = facts.game;
    let Some(city) = game.cities.get(target.city) else {
        return false;
    };
    let damage: i64 = inputs
        .iter()
        .filter(|input| {
            facts.owned_unit(input.unit).is_some_and(|unit| unit.hp > 0)
                && !query::remaining_movement(rules, game, input.unit).is_empty()
        })
        .map(|input| i64::from(input.forecast.garrison_damage))
        .sum();
    2 * damage >= i64::from(city.hp)
}

fn attack_assignments(
    rules: &Ruleset,
    facts: Facts<'_>,
    target: AssaultSite,
    inputs: &[CachedAttackInputs],
) -> Vec<AttackAssignment> {
    let game = facts.game;
    let Some(site) = fortifications::site(rules, game, FortifiedSiteId::City(target.city)) else {
        return Vec::new();
    };
    let available = inputs
        .iter()
        .filter_map(|input| {
            let unit = facts.owned_unit(input.unit)?;
            if unit.hp <= 0 || query::remaining_movement(rules, game, input.unit).is_empty() {
                return None;
            }
            let moved = query::movement::stock_route_has_moved(rules, facts, input.unit);
            let origins = input
                .origins
                .iter()
                .copied()
                .filter(|origin| !moved || origin.plot == unit.plot || origin.turns.get() > 1)
                .collect::<Vec<_>>();
            Some((input, unit.hp as u32, origins))
        })
        .collect::<Vec<_>>();
    let units = available
        .iter()
        .map(|(input, hp, origins)| AttackUnit {
            id: input.unit,
            current_hp: *hp,
            use_max_melee: false,
            forecast: input.forecast,
            origins,
        })
        .collect::<Vec<_>>();
    assign_attacks(
        AttackCityTarget {
            site: target,
            max_garrison_hp: site.inner_max.max(0) as u32,
            garrison_damage: site.inner_max.saturating_sub(site.inner_hp).max(0) as u32,
        },
        &[AttackTeam {
            slot: AssaultTeam::Land,
            units: &units,
        }],
    )
}

#[cfg(test)]
mod tests;
