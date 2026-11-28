use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::action_space::resolves;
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
        district: Some(DistrictKind::Campus),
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
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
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
            .is_installed("monument")
    }));
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(100_000);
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
    c6_sim::research::grant_boost(
        &s.rules,
        &mut s.game,
        actor,
        "pottery",
        c6_sim::research::ResearchKind::Technology,
    )
    .unwrap();
    assert_eq!(
        c6_sim::query::research_cost(&s.rules, &s.game, actor, "pottery", false),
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
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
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
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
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
    let player = s.game.players.get_mut(actor).unwrap();
    player.technologies = s.rules.technologies.keys().cloned().collect();
    // Keep the Legion available before its Man-at-Arms upgrade.
    player.technologies.remove("apprenticeship");
    player.civics = s.rules.civics.keys().cloned().collect();
    player.resources = s.rules.resources.keys().map(|k| (k.clone(), 100)).collect();
    assert!(
        c6_sim::query::can_produce(&s.rules, &s.game, city, &Production::Unit("legion".into()))
            .is_ok()
    );
    assert!(
        c6_sim::query::can_produce(
            &s.rules,
            &s.game,
            city,
            &Production::Unit("swordsman".into())
        )
        .is_err()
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
            &Production::Unit(forbidden.clone().into())
        )
        .is_err()
    );
}

#[test]
fn spy_escape_is_a_mandatory_external_decision() {
    use c6_sim::{
        engine::Obligation,
        espionage::{self, EscapeRoute, MissionState, Spy},
        ids::{PlayerId, UnitId},
        model::Unit,
        systems::SystemCommand,
    };
    let mut s = sim();
    for actor in [PlayerId(0), PlayerId(1)] {
        s.game.active_player = actor;
        let command = s
            .player_view()
            .unwrap()
            .founding_options()
            .next()
            .map(|option| Command::FoundCity {
                settler: option.settler,
                name: option.suggested_name,
            })
            .unwrap();
        s.execute(actor, command).unwrap();
    }
    let actor = PlayerId(0);
    s.game.active_player = actor;
    let city = s.game.players.get(PlayerId(1)).unwrap().cities[0];
    let plot = s.game.cities.get(city).unwrap().plot;
    let spy = s.game.units.insert(Unit {
        owner: actor,
        kind: "spy".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(1),
        ..Default::default()
    });
    s.game.players.get_mut(actor).unwrap().units.push(spy);
    s.game.systems.espionage.spies.insert(
        spy,
        Spy {
            owner: actor,
            level: 0,
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            status: MissionState::EscapeChoice {
                city,
                captor: PlayerId(1),
            },
            intel: vec![],
        },
    );
    let p = s.game.players.get_mut(actor).unwrap();
    p.technologies = s.rules.technologies.keys().cloned().collect();
    p.civics = s.rules.civics.keys().cloned().collect();
    p.research = Default::default();
    p.research.selected = Some("future_tech".into());
    p.civic_research = Default::default();
    p.civic_research.selected = Some("future_civic".into());
    let home = p.cities[0];
    configuration_fixture::repair(&mut s, actor);
    s.execute(
        actor,
        Command::SetProduction {
            city: home,
            production: Production::Unit("builder".into()),
        },
    )
    .unwrap();
    let view = s.player_view().unwrap();
    assert_eq!(view.obligations(), vec![Obligation::SpyEscape(spy)]);
    assert!(view.obligations().contains(&Obligation::SpyEscape(spy)));
    let escape = Command::System(SystemCommand::Espionage(espionage::Command::Escape {
        spy,
        route: EscapeRoute::Foot,
    }));
    assert!(
        view.obligations()
            .iter()
            .any(|need| resolves(need, &escape))
    );
    let unrelated_escape = Command::System(SystemCommand::Espionage(espionage::Command::Escape {
        spy: UnitId(u32::MAX),
        route: EscapeRoute::Foot,
    }));
    assert!(
        !view
            .obligations()
            .iter()
            .any(|need| resolves(need, &unrelated_escape))
    );
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(actor, Command::EndTurn).is_err());
    assert_eq!(before, s.snapshot_json().unwrap());
    s.execute(actor, escape).unwrap();
    assert!(
        !s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::SpyEscape(spy))
    );
    Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
}

#[test]
fn npcs_cannot_found_colonies_or_obtain_settlers_from_city_production() {
    use c6_sim::{
        engine::Currency,
        ids::PlayerId,
        model::{PlayerKind, Terrain},
        systems::SystemCommand,
        tactics,
    };
    for kind in [
        PlayerKind::Barbarian,
        PlayerKind::FreeCities,
        PlayerKind::CityState,
    ] {
        let mut s = sim();
        let actor = s.game.active_player;
        let enemy = PlayerId(1);
        s.game.players.get_mut(actor).unwrap().kind = kind;
        if kind == PlayerKind::CityState {
            crate::city_state_opening::found_city_state_capital(&mut s, actor);
        }
        let warrior = s
            .game
            .players
            .get(actor)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|id| s.game.units.get(*id).unwrap().kind == "warrior")
            .unwrap();
        let target = s
            .game
            .players
            .get(enemy)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|id| s.game.units.get(*id).unwrap().kind == "settler")
            .unwrap();
        let origin = s.game.units.get(warrior).unwrap().plot;
        let destination = s
            .game
            .board
            .neighbors(origin)
            .into_iter()
            .find(|plot| !s.game.units.iter().any(|(_, u)| u.plot == *plot))
            .unwrap();
        let tile = s.game.board.get_mut(destination).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.owner = None;
        // Keep the last major active when its settler is captured.
        let reserve = s.game.units.get(target).unwrap().clone();
        let reserve = s.game.units.insert(reserve);
        s.game.players.get_mut(enemy).unwrap().units.push(reserve);
        s.game.units.get_mut(target).unwrap().plot = destination;
        s.game.diplomacy.relation_mut(actor, enemy).at_war = true;
        c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
        s.execute(
            actor,
            Command::System(SystemCommand::Tactics(tactics::Command::CaptureCivilian {
                unit: warrior,
                target,
            })),
        )
        .unwrap();
        assert!(!s.game.units.contains(target));
        let target = s
            .game
            .units
            .iter()
            .find(|(_, unit)| {
                unit.owner == actor && unit.kind == "settler" && unit.plot == destination
            })
            .unwrap()
            .0;
        // Captured civilians regain movement on a later activation.
        s.game.units.get_mut(target).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
        let before = s.snapshot_json().unwrap();
        assert!(
            s.execute(
                actor,
                Command::FoundCity {
                    settler: target,
                    name: "Invalid colony".into()
                }
            )
            .is_err()
        );
        assert_eq!(before, s.snapshot_json().unwrap());
        assert!(
            !s.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .representative_commands()
                .iter()
                .any(|c| matches!(c, Command::FoundCity { .. }))
        );
    }
    let mut s = sim();
    let actor = s.game.active_player;
    let found = s
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    s.execute(actor, found).unwrap();
    let city = s.game.players.get(actor).unwrap().cities[0];
    s.game.cities.get_mut(city).unwrap().population = 2;
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(100_000);
    let settler = Production::Unit("settler".into());
    let production = Command::SetProduction {
        city,
        production: settler.clone(),
    };
    let purchase = Command::Purchase {
        city,
        item: settler.clone(),
        currency: Currency::Gold,
    };
    assert!(s.validate(actor, &production).is_ok());
    assert!(s.validate(actor, &purchase).is_ok());
    s.game.players.get_mut(actor).unwrap().kind = PlayerKind::CityState;
    let before = s.snapshot_json().unwrap();
    assert!(c6_sim::query::can_produce(&s.rules, &s.game, city, &settler).is_err());
    assert!(s.execute(actor, production).is_err());
    assert!(s.execute(actor, purchase).is_err());
    assert_eq!(before, s.snapshot_json().unwrap());
    let actions = s.player_view().unwrap().action_space().unwrap();
    assert!(!actions.representative_commands().iter().any(|command| {
        matches!(command,
            Command::SetProduction { production: Production::Unit(kind), .. }
            | Command::Purchase { item: Production::Unit(kind), .. } if kind.kind == "settler"
        )
    }));
}

#[test]
fn legacy_spy_choices_and_sources_load_without_rng() {
    use c6_sim::{
        espionage::{self, Mission, MissionState, Promotion, Spy},
        ids::PlayerId,
        model::Unit,
        systems::SystemCommand,
    };
    let mut s = sim();
    for actor in [PlayerId(0), PlayerId(1)] {
        s.game.active_player = actor;
        let found = s
            .player_view()
            .unwrap()
            .founding_options()
            .next()
            .map(|option| Command::FoundCity {
                settler: option.settler,
                name: option.suggested_name,
            })
            .unwrap();
        s.execute(actor, found).unwrap();
    }
    let actor = PlayerId(0);
    let host = PlayerId(1);
    s.game.active_player = actor;
    let city = s.game.players.get(host).unwrap().cities[0];
    let plot = s.game.cities.get(city).unwrap().plot;
    let spy = s.game.units.insert(Unit {
        owner: actor,
        kind: "spy".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::ONE,
        ..Default::default()
    });
    s.game.players.get_mut(actor).unwrap().units.push(spy);
    let expires = s.game.turn + 17;
    s.game.systems.espionage.spies.insert(
        spy,
        Spy {
            owner: actor,
            level: 1,
            promotions: Default::default(),
            promotion_pending: true,
            sources_until: expires,
            promotion_offers: Default::default(),
            status: MissionState::Ready { city, owner: host },
            intel: vec![],
        },
    );
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&s.snapshot_json().unwrap()).unwrap();
    let old_state = snapshot["game"]["systems"]["espionage"]
        .as_object_mut()
        .unwrap();
    for field in ["sources", "siphon_turns", "pursuit"] {
        old_state.remove(field);
    }
    old_state["spies"][spy.0.to_string()]
        .as_object_mut()
        .unwrap()
        .remove("promotion_offers");
    let before = s.game.rng.clone();
    let mut loaded = Simulator::from_snapshot_json(s.rules.clone(), &snapshot.to_string()).unwrap();
    let command = Command::System(SystemCommand::Espionage(espionage::Command::Promote {
        spy,
        promotion: Promotion::AceDriver,
    }));
    assert!(
        loaded
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command)
    );
    let estimate = espionage::success_probability(
        &loaded.rules,
        &loaded.game,
        spy,
        Mission::StealTechBoost,
        None,
    );
    assert_eq!(estimate, 74);
    loaded.execute(actor, command).unwrap();
    assert_eq!(loaded.game.rng, before);
    assert_eq!(
        espionage::success_probability(
            &loaded.rules,
            &loaded.game,
            spy,
            Mission::StealTechBoost,
            None
        ),
        estimate
    );
    let view = loaded.player_view().unwrap();
    assert_eq!(view.player(), actor);
    assert_eq!(view.spy_sources_until(spy), Some(expires));
    assert_eq!(loaded.game.systems.espionage.spies[&spy].sources_until, 0);
}
