use c6_sim::model::BuildingKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/city_state_opening.rs"]
mod city_state_opening;
use c6_sim::{
    content::stock_ruleset,
    ids::*,
    model::*,
    production::ConstructionStatus,
    research_boosts::{self as boosts, Boost, Condition, Event, Historical},
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
fn fixture() -> (Ruleset, Game, PlayerId, CityId) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let actor = PlayerId(0);
    let city = g.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: PlotId(0),
        population: 1,
        ..City::default()
    });
    g.players.get_mut(actor).unwrap().cities.push(city);
    (r, g, actor, city)
}
fn has(r: &Ruleset, g: &Game, a: PlayerId, key: ResearchKey, civic: bool) -> bool {
    boosts::eligible(r, g, a)
        .iter()
        .any(|b| b.key == key && b.civic == civic)
}
fn district(
    g: &mut Game,
    city: CityId,
    kind: DistrictKind,
    buildings: &[BuildingKind],
    plot: PlotId,
) -> DistrictId {
    let id = g.districts.insert(District {
        city,
        kind,
        plot,
        buildings: buildings.iter().copied().collect(),
        ..District::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(id);
    id
}
#[test]
fn every_full_tree_condition_has_valid_references_and_declared_inputs() {
    let r = stock_ruleset();
    let defs = boosts::definitions(&r);
    assert_eq!(defs.iter().filter(|d| !d.civic).count(), 77);
    assert_eq!(defs.iter().filter(|d| d.civic).count(), 61);
    for d in defs {
        assert!(
            boosts::missing_references(&r, &d.condition).is_empty(),
            "{} {:?}",
            d.key,
            boosts::missing_references(&r, &d.condition)
        );
        assert!(
            !boosts::input_requirements(&d.condition).is_empty(),
            "{}",
            d.key
        );
    }
    assert!(matches!(
        boosts::catalog::condition(&ResearchKey::Technology(TechnologyId::FutureTech), false),
        Condition::Unavailable(_)
    ));
    assert!(matches!(
        boosts::catalog::condition(&ResearchKey::Technology(TechnologyId::AdvancedAi), false),
        Condition::ExternalOnly(_)
    ));
}

#[test]
fn captured_unique_replacements_count_in_completed_operating_districts() {
    let (r, mut g, a, city) = fixture();
    let unique = r
        .unique_content
        .buildings
        .iter()
        .find(|(_, u)| u.replaces == Some(BuildingKind::University))
        .map(|(kind, _)| kind)
        .expect("unique university");
    district(&mut g, city, DistrictKind::Campus, &[unique], PlotId(0));
    let d = district(
        &mut g,
        city,
        DistrictKind::Campus,
        &[BuildingKind::University],
        PlotId(1),
    );
    assert!(has(
        &r,
        &g,
        a,
        ResearchKey::Technology(TechnologyId::Printing),
        false
    ));

    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::University, true);
    assert!(!has(
        &r,
        &g,
        a,
        ResearchKey::Technology(TechnologyId::Printing),
        false
    ));
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::University, false);
    assert!(has(
        &r,
        &g,
        a,
        ResearchKey::Technology(TechnologyId::Printing),
        false
    ));

    g.districts.get_mut(d).unwrap().pillaged = true;
    assert!(!has(
        &r,
        &g,
        a,
        ResearchKey::Technology(TechnologyId::Printing),
        false
    ));
}

#[test]
fn stock_specialty_threshold_counts_completed_installed_types_even_when_pillaged() {
    use c6_sim::{
        Command, Simulator,
        engine::{GameEvent, ProductionSource, emit_game_event},
    };

    let (rules, mut game, actor, city) = fixture();
    district(&mut game, city, DistrictKind::Campus, &[], PlotId(0));
    district(&mut game, city, DistrictKind::Seowon, &[], PlotId(1));
    district(&mut game, city, DistrictKind::Campus, &[], PlotId(2));
    let harbor = district(&mut game, city, DistrictKind::Harbor, &[], PlotId(3));
    let data = game.districts.get_mut(harbor).unwrap();
    data.construction = ConstructionStatus::Placed;
    data.pillaged = true;
    assert!(!has(
        &rules,
        &game,
        actor,
        ResearchKey::Technology(TechnologyId::Mathematics),
        false
    ));

    game.districts.get_mut(harbor).unwrap().construction = ConstructionStatus::Complete;
    assert!(has(
        &rules,
        &game,
        actor,
        ResearchKey::Technology(TechnologyId::Mathematics),
        false
    ));
    assert!(!has(
        &rules,
        &game,
        actor,
        ResearchKey::Civic(CivicId::CivilEngineering),
        true
    ));

    for (offset, kind) in [
        DistrictKind::HolySite,
        DistrictKind::Encampment,
        DistrictKind::CommercialHub,
        DistrictKind::TheaterSquare,
    ]
    .into_iter()
    .enumerate()
    {
        district(&mut game, city, kind, &[], PlotId(4 + offset as u32));
    }
    assert!(has(
        &rules,
        &game,
        actor,
        ResearchKey::Civic(CivicId::CivilEngineering),
        true
    ));

    district(&mut game, city, DistrictKind::Aqueduct, &[], PlotId(8));
    let unit = game.players.get(actor).unwrap().units[0];
    let rules = std::sync::Arc::new(rules);
    let tracked = [
        "Research boost: state_workforce",
        "Research boost: recorded_history",
        "Research boost: civil_engineering",
        "Research boost: mathematics",
        "Research boost: military_engineering",
    ];
    for (completion, expected) in [
        (None, Vec::new()),
        (
            Some((DistrictKind::Campus, PlotId(2))),
            tracked[..4].to_vec(),
        ),
        (
            Some((DistrictKind::Aqueduct, PlotId(8))),
            vec![tracked[0], tracked[2], tracked[3], tracked[4]],
        ),
    ] {
        let mut game = game.clone();
        if let Some((kind, plot)) = completion {
            emit_game_event(
                &mut game,
                GameEvent::ProductionCompleted {
                    actor,
                    city,
                    item: Production::District {
                        kind: kind.into(),
                        plot,
                        layout: Default::default(),
                    },
                    source: ProductionSource::Production,
                    plaza_legacy_resolved: false,
                },
            );
        }
        let report = Simulator {
            rules: rules.clone(),
            game,
        }
        .execute(actor, Command::SkipUnit { unit })
        .unwrap();
        let observed: Vec<_> = report
            .events
            .iter()
            .map(String::as_str)
            .filter(|event| tracked.contains(event))
            .collect();
        assert_eq!(observed, expected);
    }
}

#[test]
fn eligibility_uses_cross_player_facts_and_preserves_catalog_order() {
    let (r, mut g, actor, origin) = fixture();
    let rival = PlayerId(1);
    let religion = ReligionId(0);
    let player = g.players.get_mut(actor).unwrap();
    player.religion = Some(religion);
    player.met.insert(rival);
    player.technologies.insert(TechnologyId::Writing);
    player.boosted_civics.insert(CivicId::Theology);
    g.cities
        .get_mut(origin)
        .unwrap()
        .religion_followers
        .insert(religion, 1);
    let mut destination = origin;
    for followers in [2, 2, 2, 2, 1] {
        destination = g.cities.insert(City {
            owner: rival,
            population: 2,
            religion_followers: [(religion, followers)].into(),
            ..City::default()
        });
        g.players.get_mut(rival).unwrap().cities.push(destination);
    }
    let trader = g.units.insert(Unit {
        owner: rival,
        kind: UnitKind::Trader,
        ..Unit::default()
    });
    g.players.get_mut(rival).unwrap().units.push(trader);
    let route = g.trade_routes.insert(c6_sim::trade::TradeRoute {
        owner: rival,
        origin,
        destination,
        trader,
        path: vec![],
        path_domains: vec![],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    });
    let ironclad = g.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Ironclad,
        // Trigger evaluation counts a unit until it leaves the arena.
        hp: 0,
        ..Unit::default()
    });
    g.players.get_mut(actor).unwrap().units.push(ironclad);
    assert!(boosts::eligible(&r, &g, actor).is_empty());

    g.trade_routes.get_mut(route).unwrap().owner = actor;
    g.units.get_mut(trader).unwrap().owner = actor;
    g.players
        .get_mut(rival)
        .unwrap()
        .units
        .retain(|id| *id != trader);
    g.players.get_mut(actor).unwrap().units.push(trader);
    g.cities
        .get_mut(destination)
        .unwrap()
        .religion_followers
        .insert(religion, 2);
    boosts::record(&mut g, actor, Event::Occurred(Historical::CoalMineBuilt));
    assert!(!has(
        &r,
        &g,
        actor,
        ResearchKey::Technology(TechnologyId::Steel),
        false
    ));
    let coal = &mut g.board.plots[2];
    coal.owner = Some(actor);
    coal.resource = Some(ResourceKind::Coal);
    coal.improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
        pillaged: true,
    });
    let expected = [
        Boost {
            key: ResearchKey::Technology(TechnologyId::Currency),
            civic: false,
        },
        Boost {
            key: ResearchKey::Technology(TechnologyId::Steel),
            civic: false,
        },
        Boost {
            key: ResearchKey::Civic(CivicId::ReformedChurch),
            civic: true,
        },
    ];
    let rng = g.rng.clone();
    assert_eq!(boosts::eligible(&r, &g, actor), expected);
    assert_eq!(boosts::apply(&r, &mut g, actor), expected);
    assert!(boosts::apply(&r, &mut g, actor).is_empty());
    assert_eq!(g.rng, rng);
}

fn public_engine_with_two_cities() -> (c6_sim::Simulator, PlayerId, [CityId; 2]) {
    use c6_sim::{Command, Simulator};

    let rules = stock_ruleset();
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules.into(), game).unwrap();
    let actor = sim.game.active_player;
    crate::founding::found_first_city(&mut sim, actor);
    let first = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(first).unwrap().plot;
    let plot = sim
        .game
        .board
        .ids()
        .find(|plot| {
            let tile = sim.game.board.get(*plot).unwrap();
            tile.owner.is_none()
                && matches!(tile.terrain, Terrain::Grassland | Terrain::Plains)
                && sim.game.board.distance(center, *plot).unwrap() == 4
                && !sim.game.units.iter().any(|(_, unit)| unit.plot == *plot)
        })
        .unwrap();
    let settler = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Settler,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Unit::default()
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.units.push(settler);
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Second city".into(),
        },
    )
    .unwrap();
    let second = sim.game.players.get(actor).unwrap().cities[1];
    (sim, actor, [first, second])
}

fn place_improvement_worker(
    game: &mut Game,
    owner: PlayerId,
    plot: PlotId,
    kind: UnitKind,
) -> UnitId {
    let unit = game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        charges: 1,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}

#[test]
fn stock_steel_uses_owned_improvement_creation_and_the_current_coal_mine() {
    use c6_sim::{Command, Simulator, systems::SystemCommand, tactics};

    let (mut sim, actor, [city, _]) = public_engine_with_two_cities();
    let first = sim.game.cities.get(city).unwrap();
    let mut territory = first.territory.iter().copied().filter(|&p| p != first.plot);
    let [mine, farm] = std::array::from_fn(|_| territory.next().unwrap());
    let neutral = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.owner.is_none() && matches!(tile.terrain, Terrain::Grassland | Terrain::Plains)
        })
        .unwrap();
    let water = sim
        .game
        .board
        .ids()
        .find(|&plot| sim.game.board.get(plot).unwrap().terrain == Terrain::Coast)
        .unwrap();
    let ironclad = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Ironclad,
        plot: water,
        hp: 100,
        ..Unit::default()
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.units.push(ironclad);
    player.technologies.insert(TechnologyId::SiegeTactics);

    let tile = sim.game.board.get_mut(mine).unwrap();
    tile.resource = Some(ResourceKind::Coal);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
        pillaged: true,
    });
    for plot in [farm, neutral] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        tile.feature = None;
        tile.resource = None;
        tile.improvement = None;
    }
    let engineer =
        place_improvement_worker(&mut sim.game, actor, neutral, UnitKind::MilitaryEngineer);
    let steel_boosted = |game: &Game| {
        game.players
            .get(actor)
            .unwrap()
            .boosted_techs
            .contains(&TechnologyId::Steel)
    };
    assert!(has(
        &sim.rules,
        &sim.game,
        actor,
        ResearchKey::Technology(TechnologyId::Steel),
        false
    ));

    sim.execute(actor, Command::SkipUnit { unit: ironclad })
        .unwrap();
    assert!(!steel_boosted(&sim.game));

    let fort = |unit| {
        Command::System(SystemCommand::Tactics(tactics::Command::Engineer {
            unit,
            work: tactics::EngineerWork::Fort,
        }))
    };
    sim.execute(actor, fort(engineer)).unwrap();
    assert!(!steel_boosted(&sim.game));

    let mut owned_fort = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    let engineer = place_improvement_worker(
        &mut owned_fort.game,
        actor,
        farm,
        UnitKind::MilitaryEngineer,
    );
    let report = owned_fort.execute(actor, fort(engineer)).unwrap();
    assert!(steel_boosted(&owned_fort.game));
    assert!(report.events.iter().any(|s| s == "Research boost: steel"));

    let builder = place_improvement_worker(&mut sim.game, actor, farm, UnitKind::Builder);
    let report = sim
        .execute(
            actor,
            Command::ImproveTile {
                builder,
                plot: farm,
                improvement: ImprovementKind::Farm,
            },
        )
        .unwrap();
    assert!(steel_boosted(&sim.game));
    assert!(report.events.iter().any(|s| s == "Research boost: steel"));
}

#[test]
fn stock_prior_oil_snapshots_keep_research_deposits_and_plot_knowledge() {
    use c6_sim::{Command, Simulator, engine::grant_research, ordinary_content::WonderEffect};
    use std::sync::Arc;

    let (mut sim, actor, [city, _]) = public_engine_with_two_cities();
    let state = sim.game.cities.get(city).unwrap();
    let plot = state
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != state.plot
                && matches!(
                    sim.game.board.get(plot).unwrap().terrain,
                    Terrain::Grassland | Terrain::Plains
                )
        })
        .unwrap();
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.resource = Some(ResourceKind::Oil);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::OilWell,
        pillaged: false,
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert(TechnologyId::Combustion);
    player.resources.insert(ResourceKind::Oil, 3);
    player.known_plots.get_mut(&plot).unwrap().resource = Some(ResourceKind::Oil);
    boosts::record(
        &mut sim.game,
        actor,
        Event::Occurred(Historical::OilWellBuilt),
    );

    for prior_fortification in [false, true] {
        let mut prior_rules = (*sim.rules).clone();
        prior_rules
            .resources
            .get_mut(ResourceKind::Oil)
            .unwrap()
            .reveal_technology = Some(TechnologyId::Combustion);
        if prior_fortification {
            for wonder in [WonderKind::Alhambra, WonderKind::MontStMichel] {
                assert!(matches!(
                    prior_rules.wonders.get_mut(wonder).unwrap().effects.pop(),
                    Some(WonderEffect::GrantFortification(2))
                ));
            }
        }
        let legacy = Simulator {
            rules: Arc::new(prior_rules),
            game: sim.game.clone(),
        };
        let mut loaded =
            Simulator::from_snapshot_json(sim.rules.clone(), &legacy.snapshot_json().unwrap())
                .unwrap();
        let player = loaded.game.players.get(actor).unwrap();
        assert_eq!(player.known_plots[&plot].resource, Some(ResourceKind::Oil));
        assert_eq!(player.available_resource(ResourceKind::Oil), 3);
        assert!(!player.boosted_techs.contains(&TechnologyId::Plastics));
        assert_eq!(
            loaded.game.systems.research_boosts.players[&actor].counters[&Historical::OilWellBuilt],
            1
        );

        assert!(
            grant_research(
                &loaded.rules,
                &mut loaded.game,
                actor,
                &ResearchKey::Technology(TechnologyId::Refining),
                false
            )
            .unwrap()
        );
        let report = loaded
            .execute(
                actor,
                Command::ChooseResearch {
                    technology: TechnologyId::Pottery,
                },
            )
            .unwrap();
        assert!(
            report
                .events
                .iter()
                .any(|event| event == "Research boost: plastics")
        );
        assert_eq!(
            loaded
                .game
                .players
                .get(actor)
                .unwrap()
                .available_resource(ResourceKind::Oil),
            4
        );
    }
}

#[test]
fn stock_ungated_improvement_boosts_count_current_owned_exact_types() {
    use c6_sim::Command;

    for (key, improvement, minimum, civic) in [
        (
            ResearchKey::Civic(CivicId::Feudalism),
            ImprovementKind::Farm,
            6,
            true,
        ),
        (
            ResearchKey::Technology(TechnologyId::MassProduction),
            ImprovementKind::LumberMill,
            1,
            false,
        ),
        (
            ResearchKey::Technology(TechnologyId::Ballistics),
            ImprovementKind::Fort,
            2,
            false,
        ),
        (
            ResearchKey::Civic(CivicId::Environmentalism),
            ImprovementKind::SolarFarm,
            2,
            true,
        ),
    ] {
        let (mut sim, actor, cities) = public_engine_with_two_cities();
        let mut plots = cities.into_iter().flat_map(|city| {
            let city = sim.game.cities.get(city).unwrap();
            city.territory
                .iter()
                .copied()
                .filter(|&plot| plot != city.plot)
        });
        let target = plots.next().unwrap();
        let supporting: Vec<_> = plots.take(minimum - 1).collect();
        assert_eq!(supporting.len(), minimum - 1);
        for plot in std::iter::once(target).chain(supporting.iter().copied()) {
            let tile = sim.game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Grassland;
            tile.feature = None;
            tile.resource = None;
            tile.improvement = Some(Improvement {
                kind: improvement,
                pillaged: plot == target,
            });
        }
        assert!(!has(&sim.rules, &sim.game, actor, key, civic));
        let builder = place_improvement_worker(&mut sim.game, actor, target, UnitKind::Builder);
        for meets_threshold in [false, true] {
            let mut sim = c6_sim::Simulator {
                rules: sim.rules.clone(),
                game: sim.game.clone(),
            };
            if !meets_threshold {
                if let Some(plot) = supporting.last() {
                    sim.game.board.get_mut(*plot).unwrap().owner = Some(PlayerId(1));
                } else {
                    sim.game
                        .board
                        .get_mut(target)
                        .unwrap()
                        .improvement
                        .as_mut()
                        .unwrap()
                        .kind = ImprovementKind::Farm;
                }
            }
            let report = sim.execute(actor, Command::RepairTile { builder }).unwrap();
            assert_eq!(
                report.events.contains(&format!("Research boost: {key}")),
                meets_threshold,
                "{key}"
            );
        }
    }
}
