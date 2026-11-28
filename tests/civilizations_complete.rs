//! Public-description synthetic mechanics; this is not native Civ VI parity.
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Simulator,
    civilization::{self, complete as civ},
    hex::Board,
    ids::*,
    model::*,
    rules::*,
    setup::{self, GameConfig},
};
fn fixture(
    civilization: CivilizationKind,
    leader: LeaderKind,
) -> (Ruleset, Game, PlayerId, CityId) {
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
            civilization: civilization,
            leader: leader,
        }],
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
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
        ..Default::default()
    });
    let center = game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::CityCenter,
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
fn add_district(game: &mut Game, city: CityId, kind: DistrictKind) -> DistrictId {
    let plot = game.board.neighbors(game.cities.get(city).unwrap().plot)[0];
    let id = game.districts.insert(District {
        city,
        plot,
        kind,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    game.board.get_mut(plot).unwrap().district = Some(id);
    id
}
#[test]
fn aztec_district_rush_spends_one_builder_charge_and_twenty_percent_of_original_cost() {
    let (r, mut g, a, c) = fixture(CivilizationKind::Aztec, LeaderKind::Montezuma);
    let plot = g.cities.get(c).unwrap().plot;
    let unit = civ::spawn(&r, &mut g, a, UnitKind::Builder, plot).unwrap();
    g.players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert(TechnologyId::Writing);
    let target = g
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| c6_sim::query::can_place_district(&r, &g, c, *p, DistrictKind::Campus).is_ok())
        .unwrap();
    let item = Production::District {
        kind: DistrictKind::Campus,
        plot: target,
        layout: Default::default(),
    };
    let cost = c6_sim::query::production_cost_in_city(&r, &g, c, &item).unwrap();
    c6_sim::production::select(&r, &mut g, c, item).unwrap();
    let cmd = civ::Command::RushDistrict { unit, city: c };
    civ::validate(&r, &g, a, &cmd).unwrap();
    civ::apply(&r, &mut g, a, cmd);
    assert_eq!(c6_sim::production::progress(&g, c), cost / 5);
    assert_eq!(
        g.units.get(unit).unwrap().charges,
        r.units[UnitKind::Builder].charges - 1
    );
    assert_eq!(
        g.units.get(unit).unwrap().movement,
        c6_sim::MovementPoints::from_whole(0)
    );
}
#[test]
fn unifier_conversion_transfers_adjacent_units_in_order_and_consumes_melee_unit() {
    use c6_sim::{Command, action_space::Availability, engine::Error, systems::SystemCommand};

    let (mut r, mut g, a, c) = fixture(CivilizationKind::China, LeaderKind::QinUnifier);
    let plot = g.cities.get(c).unwrap().plot;
    let barbarian = g.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        ..Default::default()
    });
    let unit = civ::spawn(&r, &mut g, a, UnitKind::Warrior, plot).unwrap();
    let distant = civ::spawn(&r, &mut g, barbarian, UnitKind::Warrior, PlotId(0)).unwrap();
    configuration_fixture::repair_state(&mut r, &mut g, a);
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let cmd = civ::Command::ConvertBarbarians { unit };
    let order = Command::System(SystemCommand::Civilization(cmd.clone()));
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.player_view()
            .unwrap()
            .civilization_unit_options(unit)
            .is_empty()
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let Err(Error::Invalid(error)) = sim.execute(a, order.clone()) else {
        panic!("conversion requires an adjacent Barbarian unit");
    };
    assert_eq!(error, "no adjacent Barbarian units");
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert_eq!(
        civ::apply(&sim.rules, &mut sim.game, a, cmd.clone()),
        [error]
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);

    let neighbors = sim.game.board.neighbors(plot);
    let targets = [neighbors[1], neighbors[0]].map(|site| {
        civ::spawn(
            &sim.rules,
            &mut sim.game,
            barbarian,
            UnitKind::Warrior,
            site,
        )
        .unwrap()
    });
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let before = sim.snapshot_json().unwrap();
    let view = sim.player_view().unwrap();
    assert!(
        targets
            .iter()
            .all(|id| view.is_visible(sim.game.units.get(*id).unwrap().plot))
    );
    let choices = view.civilization_unit_options(unit);
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].availability, Availability::Known);
    assert!(choices[0].choices.contains(&order));
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.validate(a, &order).unwrap();
    let rng = sim.game.rng.clone();
    let mut direct = sim.game.clone();
    let direct_events = civ::apply(&sim.rules, &mut direct, a, cmd);
    let report = sim.execute(a, order).unwrap();
    assert_eq!(direct_events, ["civilization decision applied"]);
    assert!(report.events.starts_with(&direct_events));
    for g in [&sim.game, &direct] {
        assert_eq!(g.rng, rng);
        assert!(g.units.get(unit).is_none());
        assert_eq!(g.players.get(a).unwrap().units, targets);
        assert_eq!(g.players.get(barbarian).unwrap().units, [distant]);
        assert_eq!(g.units.get(distant).unwrap().owner, barbarian);
        for target in targets {
            assert_eq!(g.units.get(target).unwrap().owner, a);
        }
    }
}
#[test]
fn menelik_conversion_is_post_yield_and_does_not_recurse_or_consume_rng() {
    let (r, mut g, a, c) = fixture(CivilizationKind::Ethiopia, LeaderKind::MenelikIi);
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
    g.players.get_mut(a).unwrap().leader = Some(LeaderKind::Kupe);
    assert_eq!(civ::final_city_yields(&r, &g, c, base), base);
}
#[test]
fn canada_war_rules_and_explicit_early_casus_do_not_leak_to_other_leaders() {
    let (_, mut g, a, _) = fixture(CivilizationKind::Canada, LeaderKind::WilfridLaurier);
    let b = g.players.insert(Player {
        civilization: Some(PlayerCivilization::Major(CivilizationKind::Rome)),
        leader: Some(LeaderKind::Trajan),
        alive: true,
        ..Default::default()
    });
    assert!(civ::war_allowed(&g, a, b, c6_sim::diplomacy::CasusBelli::Surprise).is_err());
    assert!(civ::war_allowed(&g, b, a, c6_sim::diplomacy::CasusBelli::Surprise).is_err());
    assert!(civ::war_allowed(&g, a, b, c6_sim::diplomacy::CasusBelli::Formal).is_ok());
    g.players.get_mut(a).unwrap().leader = Some(LeaderKind::RobertTheBruce);
    assert_eq!(
        civ::early_casus(&g, a, c6_sim::diplomacy::CasusBelli::Liberation),
        Some(CivicId::DefensiveTactics)
    );
    assert_eq!(
        civ::early_casus(&g, a, c6_sim::diplomacy::CasusBelli::TerritorialExpansion),
        None
    );
}

#[test]
fn civilization_choices_use_only_observed_owner_and_terrain_facts() {
    use c6_sim::action_space::{ActionFamily, Availability};
    let (mut r, mut g, a, c) = fixture(CivilizationKind::Aztec, LeaderKind::Montezuma);
    let center = g.cities.get(c).unwrap().plot;
    let plot = g.board.neighbors(center)[0];
    let builder = civ::spawn(&r, &mut g, a, UnitKind::Builder, plot).unwrap();
    g.players
        .get_mut(a)
        .unwrap()
        .civics
        .insert(CivicId::Conservation);
    g.players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert(TechnologyId::Writing);
    let site = g
        .board
        .neighbors(center)
        .into_iter()
        .find(|p| {
            *p != plot
                && c6_sim::query::can_place_district(&r, &g, c, *p, DistrictKind::Campus).is_ok()
        })
        .unwrap();
    c6_sim::production::select(
        &r,
        &mut g,
        c,
        Production::District {
            kind: DistrictKind::Campus,
            plot: site,
            layout: Default::default(),
        },
    )
    .unwrap();
    configuration_fixture::repair_state(&mut r, &mut g, a);
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let rng = sim.game.rng.clone();
    let view = sim.player_view().unwrap();
    let choices = view.civilization_unit_options(builder);
    assert_eq!(sim.game.rng, rng);
    let commands: Vec<_> = choices
        .iter()
        .flat_map(|family| {
            assert!(matches!(family.availability, Availability::Known));
            let ActionFamily::Civilization(commands) = &family.choices else {
                panic!()
            };
            commands.iter()
        })
        .collect();
    assert!(commands.contains(&&civ::Command::RushDistrict {
        unit: builder,
        city: c
    }));
    assert!(commands.contains(&&civ::Command::PlantWoods { unit: builder }));
    for command in commands {
        civ::validate(&sim.rules, &sim.game, a, command).unwrap();
    }
    let hidden = PlotId(0);
    assert!(!view.is_visible(hidden));
    sim.game.board.get_mut(hidden).unwrap().terrain = Terrain::Ocean;
    let barbarian = sim.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        ..Default::default()
    });
    civ::spawn(
        &sim.rules,
        &mut sim.game,
        barbarian,
        UnitKind::Warrior,
        hidden,
    );
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let changed = sim.player_view().unwrap();
    assert!(!changed.is_visible(hidden));
    assert_eq!(
        serde_json::to_value(choices).unwrap(),
        serde_json::to_value(changed.civilization_unit_options(builder)).unwrap()
    );
}

#[test]
fn qhapaq_nan_remembered_mountain_keeps_placement_conditional() {
    use c6_sim::action_space::{ActionFamily, Availability};

    let (mut rules, mut game, actor, _) = fixture(CivilizationKind::Inca, LeaderKind::Pachacuti);
    let from = PlotId(0);
    let mountain = game.board.neighbors(from)[0];
    let builder = civ::spawn(&rules, &mut game, actor, UnitKind::Builder, from).unwrap();
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::ForeignTrade);
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    let tile = game.board.get_mut(mountain).unwrap();
    tile.terrain = Terrain::Mountain;
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
        pillaged: false,
    });
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    assert!(game.players.get(actor).unwrap().visible.contains(&mountain));
    rules.units.get_mut(UnitKind::Builder).unwrap().sight = 0;
    game.board.get_mut(mountain).unwrap().improvement = None;
    c6_sim::visibility::refresh_visibility(&rules, &mut game);

    let sim = Simulator {
        rules: rules.into(),
        game,
    };
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(mountain));
    let remembered = view.known_plot(mountain).unwrap();
    assert_eq!(remembered.terrain, Terrain::Mountain);
    assert_eq!(
        remembered.improvement.as_ref().unwrap().kind,
        ImprovementKind::Mine
    );
    assert!(
        view.civilization_unit_options(builder)
            .iter()
            .any(|family| {
                matches!(family.availability, Availability::Conditional { .. })
                    && matches!(&family.choices, ActionFamily::Civilization(commands)
                    if commands.contains(&civ::Command::CreateInfrastructure {
                        unit: builder, kind: ImprovementKind::QhapaqNan, plot: mountain,
                    }))
            })
    );
}

#[test]
fn civilization_starting_research_is_available_before_any_city_is_founded() {
    let rules = Ruleset::stock();
    let roster: Vec<_> = [
        (CivilizationKind::Maori, LeaderKind::Kupe),
        (CivilizationKind::Phoenicia, LeaderKind::Dido),
        (CivilizationKind::Rome, LeaderKind::Trajan),
    ]
    .into_iter()
    .map(
        |(civilization, leader)| civilization::CivilizationSelection {
            civilization: civilization,
            leader: leader,
        },
    )
    .collect();
    let game = setup::new_game_with_roster(
        &rules,
        GameConfig {
            width: 20,
            height: 12,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
        &roster,
    )
    .unwrap();
    assert!(game.cities.is_empty());
    let maori = game.players.get(PlayerId(0)).unwrap();
    assert!(maori.technologies.contains(&TechnologyId::Sailing));
    assert!(maori.technologies.contains(&TechnologyId::Shipbuilding));
    assert!(!maori.boosted_techs.contains(&TechnologyId::Writing));
    let phoenician = game.players.get(PlayerId(1)).unwrap();
    assert!(phoenician.boosted_techs.contains(&TechnologyId::Writing));
    assert!(!phoenician.technologies.contains(&TechnologyId::Writing));
    assert_eq!(
        phoenician
            .research
            .invested(&ResearchKey::Technology(TechnologyId::Writing)),
        1900
    );
    let roman = game.players.get(PlayerId(2)).unwrap();
    assert!(!roman.technologies.contains(&TechnologyId::Sailing));
    assert!(!roman.boosted_techs.contains(&TechnologyId::Writing));
}

#[test]
fn palgum_city_placement_requires_a_river_in_addition_to_its_research() {
    let (r, mut g, a, c) = fixture(CivilizationKind::Babylon, LeaderKind::Hammurabi);
    g.players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert(TechnologyId::Irrigation);
    let item = Production::Building(BuildingKind::Palgum);
    assert!(c6_sim::query::can_produce(&r, &g, c, &item).is_err());
    let center = g.cities.get(c).unwrap().plot;
    g.board.get_mut(center).unwrap().river = true;
    c6_sim::query::can_produce(&r, &g, c, &item).unwrap();
    assert!(
        c6_sim::query::can_produce(&r, &g, c, &Production::Building(BuildingKind::WaterMill))
            .is_err()
    );
}

#[test]
fn queens_bibliotheque_obeys_real_government_tiers_prerequisites_and_exclusion() {
    let (r, mut g, a, c) = fixture(CivilizationKind::Sweden, LeaderKind::Kristina);
    let plaza = add_district(&mut g, c, DistrictKind::GovernmentPlaza);
    let item = Production::Building(BuildingKind::QueensBibliotheque);
    g.players.get_mut(a).unwrap().government = Some(GovernmentKind::Monarchy);
    g.players.get_mut(a).unwrap().government_history =
        c6_sim::government::initial_history(g.players.get_mut(a).unwrap().government);
    g.players
        .get_mut(a)
        .unwrap()
        .last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&r, g.players.get_mut(a).unwrap().government);
    assert!(c6_sim::query::can_produce(&r, &g, c, &item).is_err());
    g.districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .install(BuildingKind::AncestralHall);
    g.players.get_mut(a).unwrap().government = Some(GovernmentKind::ClassicalRepublic);
    g.players.get_mut(a).unwrap().government_history =
        c6_sim::government::initial_history(g.players.get_mut(a).unwrap().government);
    g.players
        .get_mut(a)
        .unwrap()
        .last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&r, g.players.get_mut(a).unwrap().government);
    assert!(c6_sim::query::can_produce(&r, &g, c, &item).is_err());
    g.players.get_mut(a).unwrap().government = Some(GovernmentKind::Monarchy);
    g.players.get_mut(a).unwrap().government_history =
        c6_sim::government::initial_history(g.players.get_mut(a).unwrap().government);
    g.players
        .get_mut(a)
        .unwrap()
        .last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&r, g.players.get_mut(a).unwrap().government);
    c6_sim::query::can_produce(&r, &g, c, &item).unwrap();
    g.districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .install(BuildingKind::IntelligenceAgency);
    assert!(c6_sim::query::can_produce(&r, &g, c, &item).is_err());
    g.districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .remove(BuildingKind::IntelligenceAgency);
    g.players.get_mut(a).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::France));
    g.players.get_mut(a).unwrap().leader = Some(LeaderKind::CatherineDeMedici);
    assert!(c6_sim::query::can_produce(&r, &g, c, &item).is_err());
}
