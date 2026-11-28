use crate::owner_activation::next_activation;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use c6_sim::model::UnitKind;
use c6_sim::{
    diplomacy::{self, AllianceKind, CasusBelli, Command, Terms},
    engine::{Command as Action, Simulator},
    ids::{CityId, PlayerId},
    model::{Diplomacy, Game, Player, PlayerKind, Production},
    production,
    production_rules::{
        ProductionFactKind, ProductionRuleSource, adapter::unit_production_breakdown,
    },
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);
const ALLY: PlayerId = PlayerId(1);
const ENEMY: PlayerId = PlayerId(2);
const CITY_STATE: PlayerId = PlayerId(3);

fn accept_deal(rules: &Ruleset, game: &mut Game, from: PlayerId, to: PlayerId, terms: Terms) {
    let offer = game.systems.diplomacy.offers.len() as u32;
    diplomacy::apply_checked(
        rules,
        game,
        from,
        Command::Propose {
            target: to,
            give: terms.clone(),
            receive: terms,
            duration: 30,
        },
    )
    .unwrap();
    diplomacy::apply_checked(
        rules,
        game,
        to,
        Command::Respond {
            offer,
            accept: true,
        },
    )
    .unwrap();
}

fn declare(rules: &Ruleset, game: &mut Game, from: PlayerId, target: PlayerId) {
    diplomacy::apply_checked(
        rules,
        game,
        from,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();
}

fn fixture() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 1,
            barbarians: true,
            ..Default::default()
        },
    )
    .unwrap();
    let free_cities = game.players.insert(Player {
        name: "Free Cities".into(),
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Default::default()
    });
    c6_sim::district_pricing::refresh(&rules, &mut game, free_cities);
    for id in [ACTOR, ALLY, ENEMY, CITY_STATE] {
        let player = game.players.get_mut(id).unwrap();
        player.met.extend(
            [ACTOR, ALLY, ENEMY, CITY_STATE]
                .into_iter()
                .filter(|p| *p != id),
        );
        player.civics.insert(CivicId::CivilService);
    }
    accept_deal(
        &rules,
        &mut game,
        ACTOR,
        ALLY,
        Terms {
            friendship: true,
            ..Terms::default()
        },
    );
    accept_deal(
        &rules,
        &mut game,
        ACTOR,
        ALLY,
        Terms {
            alliance: Some(AllianceKind::Military),
            ..Terms::default()
        },
    );
    Simulator::new(rules, game).unwrap()
}

fn assert_settled_production(sim: &Simulator, city: CityId, unit: UnitKind, percent: i32) {
    let mut sim = Simulator::new(Arc::clone(&sim.rules), sim.game.clone()).unwrap();
    sim.execute(
        ACTOR,
        Action::SetProduction {
            city,
            production: Production::Unit(unit.into()),
        },
    )
    .unwrap();
    let base = query::city_yields(&sim.rules, &sim.game, city).production;
    assert!(base > 0);
    let base_q8 = (i64::from(base) * 256 + 50) / 100;
    let factor_q8 = 256 + i64::from(percent) * 256 / 100;
    let expected = production::ProductionWork::from_raw_q8(base_q8 * factor_q8 / 256).hundredths();
    let rate = unit_production_breakdown(&sim.rules, &sim.game, city, unit, base).unwrap();
    let alliance_source = ProductionRuleSource::Mechanic(ProductionFactKind::AlliedCommonWar);
    let alliance_percent = rate
        .contributions
        .iter()
        .find(|contribution| contribution.source == alliance_source)
        .map(|contribution| contribution.percent);
    assert_eq!(alliance_percent, (percent > 0).then_some(percent), "{unit}");
    assert_eq!(rate.amount, expected, "{unit}");
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, base),
        expected
    );

    let before = production::progress(&sim.game, city);
    next_activation(&mut sim, ACTOR);
    assert_eq!(production::progress(&sim.game, city) - before, expected);
}

#[test]
fn military_alliance_production_follows_either_partners_diplomatic_war() {
    let mut sim = fixture();
    for action in sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
    {
        if matches!(action, Action::SetPolicies { .. }) {
            sim.execute(ACTOR, action).unwrap();
            break;
        }
    }
    let found_city = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|action| matches!(action, Action::FoundCity { .. }))
        .unwrap();
    sim.execute(ACTOR, found_city).unwrap();
    let city = sim.game.players.get(ACTOR).unwrap().cities[0];
    sim.execute(
        ACTOR,
        Action::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();

    declare(&sim.rules, &mut sim.game, ALLY, ENEMY);
    assert!(!query::at_war(&sim.game, ACTOR, ENEMY));
    assert_settled_production(&sim, city, UnitKind::Warrior, 0);
    sim.game
        .systems
        .diplomacy
        .alliances
        .get_mut(&Diplomacy::key(ACTOR, ALLY))
        .unwrap()
        .experience = 8000;
    assert_settled_production(&sim, city, UnitKind::Warrior, 15);
    assert_settled_production(&sim, city, UnitKind::Builder, 0);

    sim.game.turn += 10;
    accept_deal(
        &sim.rules,
        &mut sim.game,
        ALLY,
        ENEMY,
        Terms {
            peace: true,
            ..Terms::default()
        },
    );
    assert_settled_production(&sim, city, UnitKind::Warrior, 0);

    declare(&sim.rules, &mut sim.game, ACTOR, CITY_STATE);
    assert!(!query::at_war(&sim.game, ALLY, CITY_STATE));
    assert_settled_production(&sim, city, UnitKind::Warrior, 15);
    let city_state = sim.game.players.get_mut(CITY_STATE).unwrap();
    city_state.alive = false;
    assert!(!diplomacy::allied_common_war(&sim.game, ACTOR));
}

#[test]
fn military_alliance_combat_requires_a_shared_war_against_a_living_major() {
    let Simulator { rules, mut game } = fixture();
    for (id, _) in game
        .players
        .iter()
        .filter(|(_, player)| matches!(player.kind, PlayerKind::Barbarian | PlayerKind::FreeCities))
    {
        assert!(query::at_war(&game, ACTOR, id));
        assert!(query::at_war(&game, ALLY, id));
        assert_eq!(diplomacy::alliance_combat_bonus(&game, ACTOR, id), 0);
    }

    declare(&rules, &mut game, ALLY, ENEMY);
    assert_eq!(diplomacy::alliance_combat_bonus(&game, ALLY, ENEMY), 0);
    declare(&rules, &mut game, ACTOR, ENEMY);
    assert_eq!(diplomacy::alliance_combat_bonus(&game, ACTOR, ENEMY), 5);
    assert_eq!(diplomacy::alliance_combat_bonus(&game, ALLY, ENEMY), 5);
    game.players.get_mut(ENEMY).unwrap().alive = false;
    assert_eq!(diplomacy::alliance_combat_bonus(&game, ACTOR, ENEMY), 0);

    declare(&rules, &mut game, ACTOR, CITY_STATE);
    declare(&rules, &mut game, ALLY, CITY_STATE);
    assert_eq!(
        diplomacy::alliance_combat_bonus(&game, ACTOR, CITY_STATE),
        0
    );
}
