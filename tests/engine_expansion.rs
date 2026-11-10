use c6_sim::{
    civilization::{Ability, CivilizationSelection},
    engine::{Command, Currency, Simulator},
    model::Production,
    rules::Ruleset,
    setup::{GameConfig, new_game_with_roster},
};
use std::sync::Arc;
fn sim() -> Simulator {
    let mut rules = Ruleset::stock();
    let c = rules.civilizations.get_mut("rome").unwrap();
    c.abilities.push(Ability::UnitCharges {
        unit: "builder".into(),
        extra: 2,
    });
    c.abilities.push(Ability::DistrictProduction {
        district: Some("campus".into()),
        percent: 50,
    });
    c.abilities.push(Ability::ResearchBoostPercent {
        technology: 60,
        civic: 60,
    });
    let roster = vec![
        CivilizationSelection {
            civilization: "rome".into(),
            leader: "trajan".into(),
        },
        CivilizationSelection {
            civilization: "china".into(),
            leader: "qin_shi_huang".into(),
        },
    ];
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
        &roster,
    )
    .unwrap();
    Simulator::new(Arc::new(rules), game).unwrap()
}
#[test]
fn founding_purchase_boost_and_snapshot_use_identity_effects() {
    let mut s = sim();
    let actor = s.game.active_player;
    let found = s
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
        .unwrap();
    s.execute(actor, found).unwrap();
    let p = s.game.players.get(actor).unwrap();
    let city = p.cities[0];
    assert!(s.game.cities.get(city).unwrap().districts.iter().any(|d| {
        s.game
            .districts
            .get(*d)
            .unwrap()
            .buildings
            .contains("monument")
    }));
    s.game.players.get_mut(actor).unwrap().gold = 100_000;
    s.execute(
        actor,
        Command::Purchase {
            city,
            item: Production::Unit("builder".into()),
            currency: Currency::Gold,
        },
    )
    .unwrap();
    let builder = s
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == "builder")
        .unwrap()
        .1;
    assert_eq!(builder.charges, s.rules.units["builder"].charges + 2);
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .boosted_techs
        .insert("pottery".into());
    assert_eq!(
        c6_sim::query::research_cost(
            &s.rules,
            s.game.players.get(actor).unwrap(),
            "pottery",
            false
        ),
        Some(s.rules.technologies["pottery"].cost * 40 / 100)
    );
    let saved = s.snapshot_json().unwrap();
    assert_eq!(
        saved,
        Simulator::from_snapshot_json(s.rules.clone(), &saved)
            .unwrap()
            .snapshot_json()
            .unwrap()
    );
}
#[test]
fn production_bonus_depends_on_selected_item_and_unique_units_are_scoped() {
    let mut s = sim();
    let actor = s.game.active_player;
    let found = s
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
        .unwrap();
    s.execute(actor, found).unwrap();
    let city = s.game.players.get(actor).unwrap().cities[0];
    let plot = *s
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .find(|p| s.game.board.get(**p).unwrap().city.is_none())
        .unwrap();
    s.game.cities.get_mut(city).unwrap().production = Some(Production::District {
        kind: "campus".into(),
        plot,
    });
    assert_eq!(
        c6_sim::query::production_yield(&s.rules, &s.game, city, 200),
        300
    );
    s.game.cities.get_mut(city).unwrap().production = Some(Production::Unit("builder".into()));
    assert_eq!(
        c6_sim::query::production_yield(&s.rules, &s.game, city, 200),
        200
    );
    let forbidden = s
        .rules
        .unique_content
        .iter()
        .find(|(_, u)| {
            u.kind == c6_sim::civilization::ContentKind::Unit
                && u.civilization.as_deref() == Some("china")
        })
        .unwrap()
        .0;
    assert!(
        c6_sim::query::can_produce(
            &s.rules,
            &s.game,
            city,
            &Production::Unit(forbidden.clone())
        )
        .is_err()
    );
}
