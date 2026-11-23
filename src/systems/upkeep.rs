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
        crate::congress::sample_owner_favor(game, actor);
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

/// Settle the shared round-start systems before any owner decisions.
pub(crate) fn settle_round_start(rules: &Ruleset, game: &mut Game, initial: bool) -> Vec<String> {
    crate::environment::sample_carbon_round(game);
    let mut events = Vec::new();
    if initial {
        if rules.id == crate::content::STOCK_RULESET_ID {
            crate::culture::initialize_stock_people_timeline(rules, game);
            crate::culture::check_last_prophet(rules, game);
        } else {
            crate::culture::initialize_people_races(game);
        }
    } else {
        events.extend(crate::environment::on_round(rules, game));
        events.extend(crate::diplomacy::settle_round_relations(rules, game));
    }
    events.extend(crate::congress::on_round(rules, game));
    events
}

/// Round boundary for world systems, scheduled Congress resolution and camp spawning.
/// No major-player policy is run.
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = vec![];
    crate::culture::check_last_prophet(rules, game);
    events.extend(crate::religion::on_round(rules, game));
    events.extend(crate::air::on_round(rules, game));
    events.extend(crate::espionage::on_round(rules, game));
    events.extend(crate::city_economy::on_round(rules, game));
    events.extend(crate::culture::on_round(rules, game));
    events.extend(settle_round_start(rules, game, false));
    events.extend(crate::npc::on_round(rules, game));
    events
}
