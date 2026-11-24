use super::*;
/// Run both owner system hooks for standalone callers.
/// The engine applies fallout at round close instead.
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let mut events = Vec::new();
    if active_major(game, actor) {
        crate::culture::settle_stock_tourism(rules, game, actor);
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
        true,
    ));
    if rules.id == crate::content::STOCK_RULESET_ID {
        crate::diplomacy::advance_stock_governor_activation(rules, game, actor, &mut events);
    }
    events
}

/// Recurring systems settled when the owner ends their activation.
pub(crate) fn settle_end_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    let mut events = settle_closing_systems(
        rules,
        game,
        actor,
        crate::espionage::settle_closing_spies,
        false,
    );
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
    standalone_fallout: bool,
) -> Vec<String> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    if !p.alive {
        return vec![];
    }
    let major = p.kind == PlayerKind::Major;
    let mut events = Vec::new();
    if major {
        crate::geography::turn(rules, game, actor);
        crate::culture::settle_end_turn(rules, game, actor);
        crate::religion::settle_end_turn(rules, game);
        events.extend(crate::air::reconcile(rules, game));
    }
    if standalone_fallout {
        crate::air::apply_fallout_damage(rules, game, actor);
    }
    if major {
        events.extend(advance_spies(rules, game, actor));
        events.extend(crate::diplomacy::on_player_turn(rules, game, actor));
    }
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
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    if initial && !stock {
        crate::environment::sample_carbon_round(game);
        crate::culture::initialize_people_races(game);
        return crate::congress::on_round(rules, game);
    }

    let sea_level = crate::environment::settle_round_climate(game);
    if initial {
        crate::culture::initialize_stock_people_timeline(rules, game);
    }
    crate::culture::check_last_prophet(rules, game);
    let mut events = crate::religion::on_round(rules, game);
    if !initial {
        events.extend(crate::espionage::on_round(rules, game));
        events.extend(crate::city_economy::on_round(rules, game));
        events.extend(crate::culture::on_round(rules, game));
    }
    events.extend(crate::diplomacy::settle_round_quests(rules, game));
    if !initial {
        crate::environment::settle_round_random_events(rules, game, sea_level);
        events.extend(crate::air::on_round(rules, game));
        events.extend(crate::diplomacy::settle_round_relations(rules, game));
    }
    crate::environment::settle_round_world_era(rules, game);
    events.extend(crate::congress::on_round(rules, game));
    events
}

/// Run the shared round systems and camp schedules for standalone callers.
/// No major-player policy is run.
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let mut events = settle_round_start(rules, game, false);
    events.extend(crate::npc::on_round(rules, game));
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        diplomacy::Quest,
        environment::{self, ActiveWeather, CarbonUsage, DisasterKind, Event},
        setup::{GameConfig, StartEra, new_game},
    };

    #[test]
    fn stock_opening_skips_weather_then_quests_weather_and_era_precede_congress() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                start_era: StartEra::Classical,
                city_states: 1,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let actor = game.active_player;
        let city_state = game
            .players
            .iter()
            .find(|(_, player)| player.kind == PlayerKind::CityState)
            .unwrap()
            .0;
        let storm = game
            .board
            .ids()
            .find(|&plot| {
                game.board
                    .neighbors(plot)
                    .first()
                    .is_some_and(|&next| !crate::query::is_water(game.board.get(next).unwrap()))
            })
            .unwrap();
        game.systems.environment.weather.push(ActiveWeather {
            kind: DisasterKind::Storm,
            plot: storm,
            severity: 1,
            remaining: 1,
            direction: 0,
        });
        game.systems.environment.hazards.clear();
        game.systems.geography.wonders.clear();
        let mut expected_rng = game.rng.gameplay.clone();
        let before_events = game.systems.environment.events.len();
        settle_round_start(&rules, &mut game, true);
        assert_eq!(game.systems.environment.weather.len(), 1);
        assert_eq!(game.systems.environment.events.len(), before_events);
        assert_eq!(game.rng.gameplay, expected_rng);

        game.turn += 1;
        game.systems.environment.world_era_transition_turn = Some(game.turn);
        game.systems.congress.last_session = 1;
        game.systems
            .diplomacy
            .city_states
            .get_mut(&city_state)
            .unwrap()
            .quests
            .insert(actor, Quest::Research("pottery".into()));
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert("pottery".into());
        environment::record_carbon_use(&mut game, actor, "coal", 10_000, CarbonUsage::Building);
        settle_round_start(&rules, &mut game, false);
        assert!(game.systems.diplomacy.quest_completed_era.contains(&(
            city_state,
            actor,
            Era::Classical
        )));
        assert!(game.systems.environment.weather.is_empty());
        let events: Vec<_> = game.systems.environment.events[before_events..]
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    Event::Disaster { .. } | Event::SeaRise { .. } | Event::EraChanged { .. }
                )
            })
            .collect();
        assert!(matches!(
            events.as_slice(),
            [
                Event::Disaster {
                    kind: DisasterKind::Storm,
                    ..
                },
                Event::SeaRise { phase: 1, .. },
                Event::EraChanged {
                    era: Era::Medieval,
                    ..
                },
            ]
        ));
        assert_eq!(
            environment::carbon_round_sample(&game).unwrap().turn,
            game.turn
        );
        assert_eq!(expected_rng.below(1), Some(0));
        assert_eq!(game.rng.gameplay, expected_rng);
        assert_eq!(game.phase, Phase::Decisions);
        assert!(crate::congress::open_voting(
            &rules,
            &mut game,
            &mut Vec::new()
        ));
        assert!(matches!(game.phase, Phase::WorldCongress(_)));
        assert_ne!(game.rng.gameplay, expected_rng);
    }
}
