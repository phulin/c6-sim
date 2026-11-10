//! Public-description synthetic mechanics; this is not native Civ VI parity.
use c6_sim::{
    civilization::{self, complete as civ},
    engine::{GameEvent, ProductionSource},
    hex::Board,
    ids::*,
    model::*,
    rules::*,
    setup::{self, GameConfig},
};
fn fixture(civilization: &str, leader: &str) -> (Ruleset, Game, PlayerId, CityId) {
    let rules = Ruleset::stock();
    let actor = PlayerId(0);
    let mut game = setup::new_game_with_roster(
        &rules,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
        &[civilization::CivilizationSelection {
            civilization: civilization.into(),
            leader: leader.into(),
        }],
    )
    .unwrap();
    game.board = Board::new(12, 12, false, Plot::default());
    let units: Vec<_> = game.units.ids().collect();
    for id in units {
        game.units.remove(id);
    }
    game.players.get_mut(actor).unwrap().units.clear();
    let plot = PlotId(65);
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        population: 4,
        hp: 200,
        loyalty: 100,
        capital: true,
        ..Default::default()
    });
    let center = game.districts.insert(District {
        city,
        plot,
        kind: "city_center".into(),
        ..Default::default()
    });
    let territory = game
        .board
        .neighbors(plot)
        .into_iter()
        .chain([plot])
        .collect();
    game.cities.get_mut(city).unwrap().territory = territory;
    game.cities.get_mut(city).unwrap().districts.push(center);
    for id in game.cities.get(city).unwrap().territory.clone() {
        game.board.get_mut(id).unwrap().owner = Some(actor);
    }
    let p = game.players.get_mut(actor).unwrap();
    p.cities.push(city);
    p.capital = Some(city);
    let t = game.board.get_mut(plot).unwrap();
    t.city = Some(city);
    t.district = Some(center);
    (rules, game, actor, city)
}
fn add_district(game: &mut Game, city: CityId, kind: &str) -> DistrictId {
    let plot = game.board.neighbors(game.cities.get(city).unwrap().plot)[0];
    let id = game.districts.insert(District {
        city,
        plot,
        kind: kind.into(),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    game.board.get_mut(plot).unwrap().district = Some(id);
    id
}
#[test]
fn babylon_off_selection_eureka_discovers_and_first_district_reward_is_once_per_family() {
    let (r, mut g, a, c) = fixture("babylon", "hammurabi");
    civ::grant_boost(&r, &mut g, a, "writing", false);
    assert!(g.players.get(a).unwrap().technologies.contains("writing"));
    assert_eq!(g.flow.pending_events.len(), 1);
    let state = g.rng.clone();
    civ::grant_boost(&r, &mut g, a, "writing", false);
    assert_eq!(g.rng, state);
    assert_eq!(g.flow.pending_events.len(), 1);
    let d = add_district(&mut g, c, "campus");
    let event = GameEvent::ProductionCompleted {
        actor: a,
        city: c,
        item: Production::District {
            kind: "campus".into(),
            plot: g.districts.get(d).unwrap().plot,
        },
        source: ProductionSource::Production,
    };
    civ::on_event(&r, &mut g, event.clone());
    assert!(g.districts.get(d).unwrap().buildings.contains("library"));
    g.districts.get_mut(d).unwrap().buildings.clear();
    civ::on_event(&r, &mut g, event);
    assert!(g.districts.get(d).unwrap().buildings.is_empty());
}
#[test]
fn scythian_training_double_excludes_purchases_and_ramses_uses_actual_build_cost() {
    let (r, mut g, a, c) = fixture("scythia", "tomyris");
    let item = Production::Unit("horseman".into());
    civ::on_event(
        &r,
        &mut g,
        GameEvent::ProductionCompleted {
            actor: a,
            city: c,
            item: item.clone(),
            source: ProductionSource::Purchase,
        },
    );
    assert!(g.players.get(a).unwrap().units.is_empty());
    civ::on_event(
        &r,
        &mut g,
        GameEvent::ProductionCompleted {
            actor: a,
            city: c,
            item,
            source: ProductionSource::Production,
        },
    );
    assert_eq!(g.players.get(a).unwrap().units.len(), 1);
    g.players.get_mut(a).unwrap().civilization = "egypt".into();
    g.players.get_mut(a).unwrap().leader = "ramses_ii".into();
    let old = g.players.get(a).unwrap().culture_progress;
    civ::on_event(
        &r,
        &mut g,
        GameEvent::ProductionCompleted {
            actor: a,
            city: c,
            item: Production::Building("monument".into()),
            source: ProductionSource::Production,
        },
    );
    assert_eq!(
        g.players.get(a).unwrap().culture_progress - old,
        r.buildings["monument"].cost * 15 / 100
    );
}
#[test]
fn aztec_district_rush_spends_one_builder_charge_and_twenty_percent_of_original_cost() {
    let (r, mut g, a, c) = fixture("aztec", "montezuma");
    let plot = g.cities.get(c).unwrap().plot;
    let unit = civ::spawn(&r, &mut g, a, "builder", plot).unwrap();
    let target = g.board.neighbors(plot)[0];
    g.cities.get_mut(c).unwrap().production = Some(Production::District {
        kind: "campus".into(),
        plot: target,
    });
    let cmd = civ::Command::RushDistrict { unit, city: c };
    civ::validate(&r, &g, a, &cmd).unwrap();
    civ::apply(&r, &mut g, a, cmd);
    assert_eq!(
        g.cities.get(c).unwrap().production_progress,
        r.districts["campus"].cost / 5
    );
    assert_eq!(
        g.units.get(unit).unwrap().charges,
        r.units["builder"].charges - 1
    );
    assert_eq!(g.units.get(unit).unwrap().movement, 0);
}
#[test]
fn unifier_conversion_updates_both_unit_lists_and_consumes_melee_unit() {
    let (r, mut g, a, c) = fixture("china", "qin_unifier");
    let plot = g.cities.get(c).unwrap().plot;
    let barbarian = g.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        ..Default::default()
    });
    let unit = civ::spawn(&r, &mut g, a, "warrior", plot).unwrap();
    let next = g.board.neighbors(plot)[0];
    let target = civ::spawn(&r, &mut g, barbarian, "warrior", next).unwrap();
    let cmd = civ::Command::ConvertBarbarians { unit };
    civ::validate(&r, &g, a, &cmd).unwrap();
    civ::apply(&r, &mut g, a, cmd);
    assert!(g.units.get(unit).is_none());
    assert_eq!(g.units.get(target).unwrap().owner, a);
    assert!(!g.players.get(barbarian).unwrap().units.contains(&target));
    assert!(g.players.get(a).unwrap().units.contains(&target));
    assert!(!g.players.get(a).unwrap().units.contains(&unit));
}
#[test]
fn menelik_conversion_is_post_yield_and_does_not_recurse_or_consume_rng() {
    let (r, mut g, a, c) = fixture("ethiopia", "menelik_ii");
    g.board
        .get_mut(g.cities.get(c).unwrap().plot)
        .unwrap()
        .hills = true;
    let rng = g.rng.clone();
    let base = c6_sim::yields::Yields {
        faith: 1234,
        ..Default::default()
    };
    let result = civ::final_city_yields(&r, &g, c, base);
    assert_eq!(result.science, 185);
    assert_eq!(result.culture, 185);
    assert_eq!(g.rng, rng);
    g.players.get_mut(a).unwrap().leader = "kupe".into();
    assert_eq!(civ::final_city_yields(&r, &g, c, base), base);
}
#[test]
fn canada_war_rules_and_explicit_early_casus_do_not_leak_to_other_leaders() {
    let (_, mut g, a, _) = fixture("canada", "wilfrid_laurier");
    let b = g.players.insert(Player {
        civilization: "rome".into(),
        leader: "trajan".into(),
        alive: true,
        ..Default::default()
    });
    assert!(civ::war_allowed(&g, a, b, c6_sim::diplomacy::CasusBelli::Surprise).is_err());
    assert!(civ::war_allowed(&g, b, a, c6_sim::diplomacy::CasusBelli::Surprise).is_err());
    assert!(civ::war_allowed(&g, a, b, c6_sim::diplomacy::CasusBelli::Formal).is_ok());
    g.players.get_mut(a).unwrap().leader = "robert_the_bruce".into();
    assert_eq!(
        civ::early_casus(&g, a, c6_sim::diplomacy::CasusBelli::Liberation),
        Some("defensive_tactics")
    );
    assert_eq!(
        civ::early_casus(&g, a, c6_sim::diplomacy::CasusBelli::TerritorialExpansion),
        None
    );
}
