use super::*;
/// Run both owner system hooks for standalone callers.
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let mut events = Vec::new();
    if active_major(game, actor) {
        crate::religion::settle_recurring_income(rules, game, actor);
        crate::air::settle_arsenal_maintenance(rules, game, actor);
        crate::culture::settle_great_people_conversion(rules, game, actor);
        crate::religion::settle_passive_spread(rules, game, actor);
        crate::culture::settle_great_people_points(rules, game, actor);
        events.extend(crate::trade::on_player_turn(rules, game, actor));
        events.extend(crate::congress::on_player_turn(rules, game, actor));
    }
    crate::diplomacy::settle_war_weariness(game, actor);
    events.extend(settle_closing_systems(
        rules,
        game,
        actor,
        crate::espionage::on_player_turn,
    ));
    events
}

/// Recurring systems settled when the owner ends their activation.
pub(crate) fn settle_end_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let mut events =
        settle_closing_systems(rules, game, actor, crate::espionage::settle_closing_spies);
    if active_major(game, actor) {
        events.extend(crate::trade::settle_end_turn(rules, game, actor));
    }
    events
}

fn settle_closing_systems(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    advance_spies: fn(&Ruleset, &mut Game, PlayerId) -> Vec<String>,
) -> Vec<String> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    if !p.alive {
        return vec![];
    }
    if p.kind != PlayerKind::Major {
        crate::air::apply_fallout_damage(rules, game, actor);
        return vec![];
    }
    settle_diplomatic_favor(rules, game, actor);
    crate::geography::turn(rules, game, actor);
    let mut events = crate::culture::settle_end_turn(rules, game, actor);
    crate::religion::settle_end_turn(rules, game);
    events.extend(crate::air::settle_end_turn(rules, game, actor));
    events.extend(advance_spies(rules, game, actor));
    events.extend(crate::diplomacy::on_player_turn(rules, game, actor));
    events
}

/// Settle specialized budget flows after city income.
pub(crate) fn settle_post_city_economy(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
) -> Vec<String> {
    if !active_major(game, actor) {
        return vec![];
    }
    crate::congress::on_player_turn(rules, game, actor)
}

fn active_major(game: &Game, actor: PlayerId) -> bool {
    game.players
        .get(actor)
        .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
}

fn settle_diplomatic_favor(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let suzerain_favor = game
        .players
        .iter()
        .filter(|(id, p)| {
            p.alive && p.kind == PlayerKind::CityState && suzerain(game, *id) == Some(actor)
        })
        .map(|(id, _)| {
            let base = 1;
            let modifier = game
                .systems
                .diplomacy
                .city_states
                .get(&id)
                .map_or(0, |state| {
                    crate::congress::suzerain_favor_delta(game, state.category, base)
                });
            i64::from(base) + i64::from(modifier)
        })
        .sum::<i64>();
    // The wonder scales suzerainty after Treaty Organization sets the payout.
    let suzerain_percent = 100
        + i64::from(crate::ordinary_content::suzerain_favor_percent(
            rules, game, actor,
        ));
    let suzerain_favor = suzerain_favor * suzerain_percent / 100;
    let occupied_capitals = crate::capital::occupied_foreign_major_claims(game, actor);
    let favor = crate::ordinary_content::government_and_policy_favor(rules, game, actor)
        + crate::civilization::complete::recurring_favor(rules, game, actor)
        + suzerain_favor
        + crate::diplomacy::alliance_favor(game, actor)
        + crate::religion::pagoda_favor(rules, game, actor)
        + crate::ordinary_content::infrastructure_favor(rules, game, actor)
        + i64::from(crate::congress::policy_favor(rules, game, actor))
        - i64::from(crate::congress::pollution_favor_penalty(game, actor))
        - i64::from(crate::diplomacy::recurring_grievance_favor_penalty(
            game, actor,
        ))
        - 5 * i64::from(occupied_capitals);
    // Score only what the owner actually gains from the combined flow.
    crate::congress::add_favor(
        game,
        actor,
        favor.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
    );
}
/// Round boundary: expiring treaties, scheduled congress resolution and camp spawning.
/// No major-player policy is run.
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = vec![];
    events.extend(crate::religion::on_round(rules, game));
    events.extend(crate::air::on_round(rules, game));
    events.extend(crate::congress::on_round(rules, game));
    events.extend(crate::espionage::on_round(rules, game));
    events.extend(crate::city_economy::on_round(rules, game));
    events.extend(crate::culture::on_round(rules, game));
    events.extend(crate::diplomacy::on_round(rules, game));
    events.extend(crate::environment::on_round(rules, game));
    events.extend(crate::npc::on_round(rules, game));
    events
}
