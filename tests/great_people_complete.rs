use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    culture::{self, Ability, Class, Command, Person, PersonEffect, Slot, Target, WorkKind},
    hex::Board,
    ids::*,
    model::*,
    rules::{Domain, Ruleset},
    setup::{GameConfig, new_game},
    store::Store,
};
fn fixture() -> (Ruleset, Game, CityId) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 3,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.board = Board::new(12, 12, false, Plot::default());
    g.cities = Store::new();
    g.districts = Store::new();
    g.units = Default::default();
    g.systems.culture = Default::default();
    culture::initialize_people_races(&r, &mut g);
    let plots: std::collections::BTreeSet<_> = g.board.ids().collect();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.cities.clear();
        p.capital = None;
        p.visible = plots.clone().into();
        p.gold.set_cents(1_000_000);
        p.faith = 1_000_000.into();
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        p.leader = Some(LeaderKind::Trajan);
    }
    let c = g.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(65),
        population: 15,
        territory: [PlotId(65)].into(),
        ..City::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().cities.push(c);
    g.players.get_mut(PlayerId(0)).unwrap().capital = Some(c);
    g.board.get_mut(PlotId(65)).unwrap().owner = Some(PlayerId(0));
    g.board.get_mut(PlotId(65)).unwrap().city = Some(c);
    for kind in [
        DistrictKind::CityCenter,
        DistrictKind::Campus,
        DistrictKind::CommercialHub,
        DistrictKind::IndustrialZone,
        DistrictKind::HolySite,
        DistrictKind::TheaterSquare,
        DistrictKind::Harbor,
        DistrictKind::Spaceport,
        DistrictKind::EntertainmentComplex,
        DistrictKind::Aerodrome,
    ] {
        let d = g.districts.insert(District {
            city: c,
            kind: kind.into(),
            plot: PlotId(65),
            ..District::default()
        });
        g.cities.get_mut(c).unwrap().districts.push(d);
    }
    (r, g, c)
}
fn person(g: &mut Game, key: &str, plot: PlotId) -> u32 {
    let d = culture::PersonDefId::from_key(key).unwrap().definition();
    let id = g.systems.culture.people.len() as u32;
    g.systems.culture.people.push(Person {
        definition: d.id,
        owner: PlayerId(0),
        charges: culture::definition_charges(d),
        location: culture::PersonLocation::OnMap {
            embarked: false,
            plot,
            movement: c6_sim::MovementPoints::from_whole(4),
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    id
}
fn activate(r: &Ruleset, g: &mut Game, id: u32, target: Target) {
    let cmd = Command::Activate { person: id, target };
    culture::validate(r, g, PlayerId(0), &cmd).unwrap();
    culture::apply(r, g, PlayerId(0), cmd);
}
fn district(g: &Game, c: CityId, kind: DistrictKind) -> DistrictId {
    *g.cities
        .get(c)
        .unwrap()
        .districts
        .iter()
        .find(|id| g.districts.get(**id).unwrap().kind == kind)
        .unwrap()
}

fn stacking_unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        charges: 1,
        movement: c6_sim::MovementPoints::from_whole(4),
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn remember_stacking_map(game: &mut Game, actor: PlayerId) {
    game.players.get_mut(actor).unwrap().known_plots = game
        .board
        .ids()
        .map(|plot| (plot, game.board.get(plot).unwrap().clone()))
        .collect();
}

fn stacking_command(command: Command) -> c6_sim::engine::Command {
    c6_sim::engine::Command::System(c6_sim::systems::SystemCommand::Culture(command))
}

fn add_stacking_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        territory: [plot].into(),
        ..City::default()
    });
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.owner = Some(owner);
    game.players.get_mut(owner).unwrap().cities.push(city);
    city
}

fn add_retreat_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let city = add_stacking_city(game, owner, plot);
    let center = game.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    game.board.get_mut(plot).unwrap().district = Some(center);
    city
}

#[test]
fn every_noncreator_can_activate_its_real_effect_family() {
    let (r, origin, c) = fixture();
    for d in culture::roster()
        .iter()
        .filter(|d| matches!(d.ability, Ability::Effects(_)))
    {
        let mut g = origin.clone();
        let mut target = Target::City(c);
        let mut plot = PlotId(65);
        let Ability::Effects(effects) = &d.ability else {
            unreachable!()
        };
        if effects.iter().any(|e|matches!(e,PersonEffect::Spawn{unit,..} if r.units.get(*unit).is_some_and(|u|u.domain==Domain::Sea))||matches!(e,PersonEffect::NavalMelee)) {g.board.get_mut(plot).unwrap().terrain=Terrain::Coast;target=Target::Plot(plot);}
        if effects.iter().any(|e| {
            matches!(
                e,
                PersonEffect::Promotion { .. } | PersonEffect::Formation(_)
            )
        }) {
            let key = if d.class == Class::Admiral {
                UnitKind::Galley
            } else {
                UnitKind::Warrior
            };
            let u = g.units.insert(Unit {
                owner: PlayerId(0),
                kind: key.into(),
                plot,
                hp: 100,
                ..Unit::default()
            });
            g.players.get_mut(PlayerId(0)).unwrap().units.push(u);
            target = Target::Unit(u);
        }
        if effects.iter().any(|e| {
            matches!(
                e,
                PersonEffect::WonderProduction { .. } | PersonEffect::TreasuryWonder
            )
        }) {
            let key = r.wonders.keys().next().unwrap().clone();
            g.cities.get_mut(c).unwrap().production = Some(Production::Wonder {
                kind: key.into(),
                plot: PlotId(66),
                layout: Default::default(),
            });
        }
        if effects
            .iter()
            .any(|e| matches!(e, PersonEffect::ProjectProduction(_)))
        {
            g.cities.get_mut(c).unwrap().production =
                Some(Production::Project(ProjectKind::LaunchEarthSatellite));
        }
        let city = g.cities.get_mut(c).unwrap();
        if let Some(item) = city.production.clone() {
            city.production_bank
                .investments
                .push(c6_sim::production::ProductionInvestment {
                    item,
                    invested: 0.into(),
                    completion_overflow: None,
                    upfront_resources: Default::default(),
                    pending_unit_carbon_payer: None,
                    started_turn: g.turn,
                });
        }
        if effects.iter().any(|e| matches!(e, PersonEffect::AnnexTile)) {
            plot = PlotId(66);
            target = Target::Plot(plot);
        }
        if effects
            .iter()
            .any(|e| matches!(e, PersonEffect::TileLuxury))
        {
            g.board.get_mut(plot).unwrap().resource = Some(
                r.resources
                    .iter()
                    .find(|(_, r)| r.class == c6_sim::rules::ResourceClass::Luxury)
                    .unwrap()
                    .0
                    .into(),
            );
            target = Target::Plot(plot);
        }
        if effects.iter().any(|e| {
            matches!(
                e,
                PersonEffect::CityStateEnvoys(_)
                    | PersonEffect::CityStateSuzerain
                    | PersonEffect::AbsorbCityState
            )
        }) {
            let cs = g
                .players
                .iter()
                .find(|(_, p)| p.kind == PlayerKind::CityState)
                .unwrap()
                .0;
            let c2 = g.cities.insert(City {
                owner: cs,
                founder: cs,
                plot,
                ..City::default()
            });
            g.players.get_mut(cs).unwrap().cities.push(c2);
            target = Target::City(c2);
        }
        if effects
            .iter()
            .any(|e| matches!(e,PersonEffect::Building(k) if *k == BuildingKind::Lighthouse))
        {
            target = Target::District(district(&g, c, DistrictKind::Harbor));
        }
        if effects
            .iter()
            .any(|e| matches!(e, PersonEffect::DistrictBonus { .. }))
        {
            target = Target::District(district(
                &g,
                c,
                if d.id == c6_sim::culture::PersonDefId::JosephPaxton {
                    DistrictKind::EntertainmentComplex
                } else if d.id == c6_sim::culture::PersonDefId::HildegardOfBingen {
                    DistrictKind::HolySite
                } else if d.id == c6_sim::culture::PersonDefId::MarinaRaskova {
                    DistrictKind::Aerodrome
                } else {
                    DistrictKind::IndustrialZone
                },
            ));
        }
        if effects.iter().any(|e| matches!(e, PersonEffect::Relic)) {
            let id = district(&g, c, DistrictKind::HolySite);
            g.districts
                .get_mut(id)
                .unwrap()
                .buildings
                .install(BuildingKind::Temple);
            target = Target::Slot(Slot {
                city: c,
                owner: BuildingKind::Temple.into(),
                index: 0,
            });
        }
        match d.activation_site {
            culture::ActivationSite::FriendlyForeignCampus => {
                let host = PlayerId(1);
                let foreign = g.cities.insert(City {
                    owner: host,
                    founder: host,
                    plot: PlotId(66),
                    territory: [plot, PlotId(66)].into(),
                    ..City::default()
                });
                g.players.get_mut(host).unwrap().cities.push(foreign);
                let site = g.districts.insert(District {
                    city: foreign,
                    kind: DistrictKind::Campus,
                    plot,
                    ..District::default()
                });
                g.cities.get_mut(foreign).unwrap().districts.push(site);
                g.board.get_mut(plot).unwrap().district = Some(site);
                g.systems
                    .diplomacy
                    .treaties
                    .push(c6_sim::diplomacy::Treaty {
                        agreement: 0,
                        from: host,
                        to: PlayerId(0),
                        until: g.turn + 30,
                        terms: c6_sim::diplomacy::Terms {
                            open_borders: true,
                            ..Default::default()
                        },
                    });
                target = Target::District(site);
            }
            culture::ActivationSite::OwnedTheaterWithArtifacts => {
                let site = district(&g, c, DistrictKind::TheaterSquare);
                g.board.get_mut(plot).unwrap().district = Some(site);
                g.systems.culture.works.push(culture::Work {
                    name: "Current city artifact".into(),
                    creator: "fixture_other".into(),
                    kind: WorkKind::Artifact,
                    era: Era::Ancient,
                    origin: PlayerId(1),
                    location: Slot {
                        city: c,
                        owner: BuildingKind::Palace.into(),
                        index: 0,
                    }
                    .into(),
                });
                target = Target::District(site);
            }
            culture::ActivationSite::OwnedHarbor | culture::ActivationSite::OwnedCityCenter => {
                let kind = if d.activation_site == culture::ActivationSite::OwnedHarbor {
                    DistrictKind::Harbor
                } else {
                    DistrictKind::CityCenter
                };
                let site = district(&g, c, kind);
                g.board.get_mut(plot).unwrap().district = Some(site);
                target = Target::District(site);
            }
            culture::ActivationSite::Ordinary => {}
        }
        let id = person(&mut g, d.id.key(), plot);
        let before = g.systems.culture.people[id as usize].charges;
        let cmd = Command::Activate { person: id, target };
        assert!(
            culture::validate(&r, &g, PlayerId(0), &cmd).is_ok(),
            "{} {:?}",
            d.id,
            cmd
        );
        culture::apply(&r, &mut g, PlayerId(0), cmd);
        assert_eq!(
            g.systems.culture.people[id as usize].charges,
            before - 1,
            "{}",
            d.id
        );
    }
}
fn loyalty_retirement_site(
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
) -> DistrictId {
    let district = game.districts.insert(District {
        city,
        plot,
        kind,
        ..District::default()
    });
    let city = game.cities.get_mut(city).unwrap();
    city.districts.push(district);
    city.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(city.owner);
    tile.district = Some(district);
    if kind != DistrictKind::CityCenter {
        tile.terrain = Terrain::Coast;
    }
    district
}

#[test]
fn loyalty_retirements_require_the_owned_district_under_the_person() {
    use c6_sim::{MovementPoints, engine::Simulator, production::ConstructionStatus};

    for (key, kind) in [
        ("togo_heihachiro", DistrictKind::Harbor),
        ("sudirman", DistrictKind::CityCenter),
        ("aethelflaed", DistrictKind::CityCenter),
    ] {
        let (rules, mut game, city) = fixture();
        game.districts = Store::new();
        game.cities.get_mut(city).unwrap().districts.clear();
        let actor = game.active_player;
        let naval = kind == DistrictKind::Harbor;
        let center = game.cities.get(city).unwrap().plot;
        let (correct, start) = if naval {
            (PlotId(66), center)
        } else {
            (center, PlotId(64))
        };
        let site = loyalty_retirement_site(&mut game, city, correct, kind);
        let (wrong, wrong_kind) = if naval {
            (center, DistrictKind::CityCenter)
        } else {
            (PlotId(66), DistrictKind::Harbor)
        };
        let wrong_site = loyalty_retirement_site(&mut game, city, wrong, wrong_kind);
        let foreign = add_stacking_city(&mut game, PlayerId(1), PlotId(88));
        let foreign_plot = if naval { PlotId(89) } else { PlotId(88) };
        let foreign_site = loyalty_retirement_site(&mut game, foreign, foreign_plot, kind);
        let target_unit = stacking_unit(
            &mut game,
            actor,
            if naval {
                UnitKind::Galley
            } else {
                UnitKind::Warrior
            },
            correct,
        );
        let id = person(&mut game, key, wrong);
        remember_stacking_map(&mut game, actor);
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };

        let at = |sim: &mut Simulator, plot, movement| {
            sim.game.systems.culture.people[id as usize].location =
                culture::PersonLocation::OnMap {
                    plot,
                    movement: MovementPoints::from_whole(movement),
                    embarked: false,
                };
        };
        let check = |sim: &Simulator, targets: &[Target], expected| {
            let view = sim.player_view().unwrap();
            let advertised = view.culture_options(culture::DecisionScope::Person(id));
            for choice in &advertised {
                assert_eq!(
                    view.culture_availability(&choice.command),
                    Some(choice.availability.clone())
                );
            }
            for target in targets {
                let command = stacking_command(Command::Activate {
                    person: id,
                    target: target.clone(),
                });
                assert_eq!(
                    sim.validate(actor, &command).is_ok(),
                    expected,
                    "{key}: {command:?}"
                );
                assert_eq!(view.allows(&command).unwrap(), expected);
                assert_eq!(
                    advertised
                        .iter()
                        .any(|choice| stacking_command(choice.command.clone()) == command),
                    expected,
                    "{key}: {command:?}",
                );
            }
        };
        let aliases = [
            Target::City(city),
            Target::District(site),
            Target::Plot(correct),
        ];
        check(&sim, &aliases, false);
        check(
            &sim,
            &[
                Target::District(wrong_site),
                Target::Plot(wrong),
                Target::Unit(target_unit),
            ],
            false,
        );
        at(&mut sim, foreign_plot, 4);
        check(
            &sim,
            &[
                Target::City(foreign),
                Target::District(foreign_site),
                Target::Plot(foreign_plot),
            ],
            false,
        );

        at(&mut sim, start, 1);
        let travel = stacking_command(Command::MovePerson {
            person: id,
            to: correct,
        });
        assert!(sim.player_view().unwrap().allows(&travel).unwrap());
        sim.execute(actor, travel).unwrap();
        assert_eq!(
            culture::person_position(&sim.game, id),
            Some((correct, MovementPoints::ZERO))
        );
        check(&sim, &aliases, false);
        at(&mut sim, correct, 4);
        check(&sim, &aliases, true);
        check(
            &sim,
            &[
                Target::City(foreign),
                Target::District(wrong_site),
                Target::Plot(wrong),
            ],
            false,
        );

        sim.game.districts.get_mut(site).unwrap().construction = ConstructionStatus::Placed;
        check(&sim, &aliases, false);
        sim.game.districts.get_mut(site).unwrap().construction = ConstructionStatus::Complete;
        sim.game.districts.get_mut(site).unwrap().pillaged = true;
        check(&sim, &aliases, false);
        sim.game.districts.get_mut(site).unwrap().pillaged = false;
        sim.game.board.get_mut(correct).unwrap().owner = Some(PlayerId(1));
        check(&sim, &aliases, false);
        sim.game.board.get_mut(correct).unwrap().owner = Some(actor);

        if naval {
            let player = sim.game.players.get_mut(actor).unwrap();
            player.civilization = Some(PlayerCivilization::Major(CivilizationKind::England));
            player.leader = Some(LeaderKind::Victoria);
            check(&sim, &aliases, true);
            sim.game.districts.get_mut(site).unwrap().kind = DistrictKind::RoyalNavyDockyard;
            check(&sim, &aliases, true);
            sim.game.districts.get_mut(site).unwrap().kind = DistrictKind::Cothon;
            check(&sim, &aliases, false);
        }
    }
}

#[test]
fn aethelflaed_retires_without_granting_a_knight_and_city_transfer_clears_her_loyalty() {
    use c6_sim::{diplomacy, engine};

    let (rules, mut game, city) = fixture();
    let actor = game.active_player;
    let recipient = PlayerId(1);
    let center = game.cities.get(city).unwrap().plot;
    game.districts = Store::new();
    game.cities.get_mut(city).unwrap().districts.clear();
    loyalty_retirement_site(&mut game, city, center, DistrictKind::CityCenter);
    add_retreat_city(&mut game, actor, PlotId(88));
    let warrior = stacking_unit(&mut game, actor, UnitKind::Warrior, center);
    let rest_of_loyalty = 6;
    let other_retirement = person(&mut game, "sudirman", center);
    activate(&rules, &mut game, other_retirement, Target::City(city));
    let id = person(&mut game, "aethelflaed", center);
    remember_stacking_map(&mut game, actor);
    let mut sim = engine::Simulator {
        rules: rules.into(),
        game,
    };
    let command = stacking_command(Command::Activate {
        person: id,
        target: Target::City(city),
    });
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    sim.execute(actor, command).unwrap();
    assert_eq!(
        sim.game.systems.culture.people[id as usize].location,
        culture::PersonLocation::Retired
    );
    assert_eq!(sim.game.players.get(actor).unwrap().units, [warrior]);
    let loyalty = |sim: &engine::Simulator| {
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).great_people
    };
    assert_eq!(loyalty(&sim), rest_of_loyalty + 2);
    let saved = serde_json::to_string(&sim.game.systems.culture.people_effects).unwrap();
    sim.game.systems.culture.people_effects = serde_json::from_str(&saved).unwrap();
    assert_eq!(loyalty(&sim), rest_of_loyalty + 2);

    engine::transfer_city(&sim.rules, &mut sim.game, city, recipient).unwrap();
    assert_eq!(loyalty(&sim), rest_of_loyalty);
    engine::transfer_city(&sim.rules, &mut sim.game, city, actor).unwrap();
    assert_eq!(loyalty(&sim), rest_of_loyalty);
}

#[test]
fn tupac_records_musketman_replacements_and_trader_grants_leave_strengths_unchanged() {
    use c6_sim::engine::Simulator;

    let (rules, mut game, city) = fixture();
    let actor = game.active_player;
    let player = game.players.get_mut(actor).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Spain));
    player.leader = Some(LeaderKind::PhilipIi);
    let center = game.cities.get(city).unwrap().plot;
    let city_center = district(&game, city, DistrictKind::CityCenter);
    let campus = district(&game, city, DistrictKind::Campus);
    let commercial_hub = district(&game, city, DistrictKind::CommercialHub);
    let city_state = game.cities.get_mut(city).unwrap();
    city_state.districts = vec![city_center, campus, commercial_hub];
    for (site, plot) in [(campus, PlotId(66)), (commercial_hub, PlotId(67))] {
        game.districts.get_mut(site).unwrap().plot = plot;
        city_state.territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.district = Some(site);
        tile.owner = Some(actor);
    }
    game.board.get_mut(center).unwrap().district = Some(city_center);
    game.systems.tactics.strongest_melee.remove(&actor);
    game.systems.tactics.strongest_ranged.remove(&actor);
    let tupac = person(&mut game, "tupac_amaru", center);
    remember_stacking_map(&mut game, actor);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(
        actor,
        stacking_command(Command::Activate {
            person: tupac,
            target: Target::City(city),
        }),
    )
    .unwrap();
    let granted: Vec<_> = sim
        .game
        .units
        .iter()
        .map(|(_, unit)| (unit.kind, unit.plot))
        .collect();
    assert_eq!(
        granted,
        [
            (UnitKind::Conquistador, PlotId(66)),
            (UnitKind::Conquistador, PlotId(67))
        ]
    );
    let expected = sim.rules.units[UnitKind::Conquistador].melee;
    assert_eq!(sim.game.systems.tactics.strongest_melee[&actor], expected);
    assert!(
        !sim.game
            .systems
            .tactics
            .strongest_ranged
            .contains_key(&actor)
    );

    for key in ["marco_polo", "zheng_he"] {
        let merchant = person(&mut sim.game, key, PlotId(67));
        sim.execute(
            actor,
            stacking_command(Command::Activate {
                person: merchant,
                target: Target::District(commercial_hub),
            }),
        )
        .unwrap();
        assert_eq!(sim.game.systems.tactics.strongest_melee[&actor], expected);
        assert!(
            !sim.game
                .systems
                .tactics
                .strongest_ranged
                .contains_key(&actor)
        );
    }
    assert_eq!(
        sim.game
            .units
            .iter()
            .filter(|(_, unit)| unit.kind == UnitKind::Trader)
            .count(),
        2
    );
}

#[test]
fn physical_travel_and_activation_reject_remote_city_and_replenish_on_turn() {
    let (r, mut g, c) = fixture();
    let id = person(&mut g, "euclid", PlotId(0));
    let cmd = Command::Activate {
        person: id,
        target: Target::City(c),
    };
    assert!(culture::validate(&r, &g, PlayerId(0), &cmd).is_err());
    let to = g.board.neighbors(PlotId(0))[0];
    let cmd = Command::MovePerson { person: id, to };
    culture::validate(&r, &g, PlayerId(0), &cmd).unwrap();
    culture::apply(&r, &mut g, PlayerId(0), cmd);
    assert_eq!(
        culture::person_position(&g, id).unwrap().1,
        c6_sim::MovementPoints::from_whole(3)
    );
    g.systems.culture.people[id as usize].location = culture::PersonLocation::OnMap {
        embarked: false,
        plot: PlotId(65),
        movement: c6_sim::MovementPoints::from_whole(4),
    };
    activate(&r, &mut g, id, Target::City(c));
    assert!(
        g.players
            .get(PlayerId(0))
            .unwrap()
            .boosted_techs
            .contains(&TechnologyId::Mathematics)
    );
    assert_eq!(g.systems.culture.people[id as usize].charges, 0);
}
#[test]
fn tupac_amaru_requires_a_city_and_an_installed_musketman() {
    use c6_sim::engine::{Error, Simulator};
    use std::sync::Arc;

    let (rules, mut game, _) = fixture();
    let actor = game.active_player;
    let host = PlayerId(1);
    let center = PlotId(104);
    let neighbors = game.board.neighbors(center);
    let district_plot = neighbors[0];
    let city = add_stacking_city(&mut game, host, center);
    let campus = game.districts.insert(District {
        city,
        kind: DistrictKind::Campus,
        plot: district_plot,
        ..District::default()
    });
    let host_city = game.cities.get_mut(city).unwrap();
    host_city.territory.insert(district_plot);
    host_city.districts.push(campus);
    let tile = game.board.get_mut(district_plot).unwrap();
    tile.district = Some(campus);
    tile.owner = Some(host);
    let warrior = stacking_unit(&mut game, actor, UnitKind::Warrior, neighbors[1]);
    let person = person(&mut game, "tupac_amaru", center);
    remember_stacking_map(&mut game, actor);

    let rules = Arc::new(rules);
    let mut sim = Simulator {
        rules: rules.clone(),
        game,
    };
    let activation = |target| stacking_command(Command::Activate { person, target });
    let reject = |sim: &mut Simulator, target| {
        let command = activation(target);
        let before = sim.snapshot_json().unwrap();
        let error =
            Error::Invalid("culture command prerequisites unmet or ability unsupported".into());
        assert_eq!(sim.validate(actor, &command), Err(error.clone()));
        assert_eq!(sim.execute(actor, command).unwrap_err(), error);
        assert_eq!(sim.snapshot_json().unwrap(), before);
    };
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&activation(Target::Unit(warrior)))
    );
    reject(&mut sim, Target::Unit(warrior));
    Arc::make_mut(&mut sim.rules)
        .units
        .remove(UnitKind::Musketman);
    reject(&mut sim, Target::City(city));
    sim.rules = rules;

    let activate_city = activation(Target::City(city));
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&activate_city)
    );
    sim.execute(actor, activate_city).unwrap();
    assert!(sim.game.units.iter().any(|(_, unit)| unit.owner == actor
        && unit.plot == district_plot
        && unit.kind == UnitKind::Musketman));
    assert_eq!(sim.game.systems.culture.people[person as usize].charges, 0);
    assert_eq!(
        sim.game.systems.culture.people[person as usize].activations,
        1
    );
}

#[test]
fn commander_aura_era_range_retirement_and_external_promotion() {
    let (r, mut g, _) = fixture();
    let p = person(&mut g, "hannibal_barca", PlotId(65));
    let id = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: UnitKind::Swordsman,
        hp: 100,
        plot: PlotId(65),
        ..Unit::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().units.push(id);
    assert_eq!(culture::military_aura(&r, &g, id), (5, 1));
    activate(&r, &mut g, p, Target::Unit(id));
    assert!(g.units.get(id).unwrap().promotions.is_empty());
    assert_eq!(g.units.get(id).unwrap().experience, 0);
    assert_eq!(c6_sim::tactics::free_promotion_count(&g, id), 1);
    assert_eq!(culture::military_aura(&r, &g, id), (0, 0));
    let p = person(&mut g, "el_cid", PlotId(65));
    activate(&r, &mut g, p, Target::Unit(id));
    assert_eq!(c6_sim::tactics::formation(&g, id), 2);
    assert_eq!(culture::unit_retirement_bonuses(&r, &g, id).0, 0);
    assert_eq!(
        c6_sim::query::unit_stats(&r, &g, id).unwrap().melee,
        r.units[UnitKind::Swordsman].melee + 10
    );
    let p = person(&mut g, "hanno_the_navigator", PlotId(66));
    g.board.get_mut(PlotId(66)).unwrap().terrain = Terrain::Coast;
    activate(&r, &mut g, p, Target::Plot(PlotId(66)));
    let (new, u) = g.units.iter().find(|(new, _)| *new != id).unwrap();
    assert_eq!(u.kind, UnitKind::Galley);
    assert_eq!(r.units[u.kind].class, c6_sim::rules::UnitClass::NavalMelee);
    assert_eq!(culture::unit_retirement_bonuses(&r, &g, new).1, 2);
    assert_eq!(
        u.movement,
        c6_sim::MovementPoints::from_whole(r.units[u.kind].movement + 2)
    );
}

#[test]
fn commander_auras_follow_owner_domain_era_and_live_position() {
    let (rules, mut game, _) = fixture();
    let owner = PlayerId(0);
    let coast = PlotId(66);
    game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    let land = stacking_unit(&mut game, owner, UnitKind::Swordsman, PlotId(65));
    let sea = stacking_unit(&mut game, owner, UnitKind::Quadrireme, coast);
    let foreign = stacking_unit(&mut game, PlayerId(1), UnitKind::Swordsman, PlotId(68));
    let general = person(&mut game, "hannibal_barca", PlotId(67));
    assert_eq!(game.board.distance(PlotId(65), PlotId(67)), Some(2));
    assert_eq!(culture::military_aura(&rules, &game, land), (5, 1));
    assert_eq!(culture::military_aura(&rules, &game, sea), (0, 0));
    assert_eq!(culture::military_aura(&rules, &game, foreign), (0, 0));

    for (kind, bonus) in [
        (UnitKind::Knight, (5, 1)),
        (UnitKind::Warrior, (0, 0)),
        (UnitKind::Musketman, (0, 0)),
        (UnitKind::Builder, (0, 0)),
    ] {
        game.units.get_mut(land).unwrap().kind = kind.into();
        assert_eq!(culture::military_aura(&rules, &game, land), bonus, "{kind}");
    }
    game.units.get_mut(land).unwrap().kind = UnitKind::Swordsman;
    let second_general = person(&mut game, "boudica", PlotId(64));
    assert_eq!(culture::military_aura(&rules, &game, land), (5, 1));
    game.systems.culture.people[second_general as usize].charges = 0;
    culture::move_person_to(&mut game, general, PlotId(68), c6_sim::MovementPoints::ZERO);
    assert_eq!(game.board.distance(PlotId(65), PlotId(68)), Some(3));
    assert_eq!(culture::military_aura(&rules, &game, land), (0, 0));

    let admiral = person(&mut game, "gaius_duilius", coast);
    assert_eq!(culture::military_aura(&rules, &game, land), (0, 0));
    assert_eq!(culture::military_aura(&rules, &game, sea), (5, 1));
    game.systems.culture.people[admiral as usize].location = culture::PersonLocation::Unit(sea);
    assert_eq!(culture::military_aura(&rules, &game, sea), (0, 0));
}

#[test]
fn commander_strength_stacks_with_drone_and_tagma_in_bombardment() {
    use c6_sim::{
        engine::{AttackMode, AttackTarget, Command as EngineCommand, Simulator},
        query::unit_stats,
        tactics::combat_damage,
    };

    let (rules, mut game, _) = fixture();
    let owner = PlayerId(0);
    let opponent = PlayerId(1);
    game.diplomacy.relation_mut(owner, opponent).at_war = true;
    let attacker = stacking_unit(&mut game, owner, UnitKind::Catapult, PlotId(70));
    let defender = stacking_unit(&mut game, opponent, UnitKind::Warrior, PlotId(71));
    let baseline = unit_stats(&rules, &game, attacker).unwrap();
    let defense = unit_stats(&rules, &game, defender).unwrap().melee;
    person(&mut game, "hannibal_barca", PlotId(69));
    stacking_unit(&mut game, owner, UnitKind::Tagma, PlotId(69));
    stacking_unit(&mut game, owner, UnitKind::Drone, PlotId(70));

    let supported = unit_stats(&rules, &game, attacker).unwrap();
    assert_eq!(supported.range, baseline.range + 1);
    assert_eq!(supported.bombard, baseline.bombard + 5 + 5);
    assert_eq!(supported.movement, baseline.movement.with_whole_bonus(1));
    let catapult = game.units.get_mut(attacker).unwrap();
    catapult.movement = supported.movement;
    catapult.movement_start = Some(supported.movement);
    catapult.attacks_remaining = 1;
    let mut rng = game.rng.clone();
    let roll = 24 + rng.gameplay.below(12).unwrap();
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(
        owner,
        EngineCommand::Attack {
            mode: AttackMode::Bombard,
            attacker,
            target: AttackTarget::Unit(defender),
        },
    )
    .unwrap();
    assert_eq!(
        sim.game.units.get(defender).unwrap().hp,
        100 - combat_damage(supported.bombard + 4 - 17 - defense, roll),
    );
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn merchant_city_and_empire_bonuses_resources_and_governor_are_real() {
    let (r, mut g, c) = fixture();
    let p = person(&mut g, "marco_polo", PlotId(65));
    activate(&r, &mut g, p, Target::City(c));
    assert_eq!(g.systems.culture.trade_capacity[&PlayerId(0)], 1);
    assert!(g.units.iter().any(|(_, u)| u.kind == UnitKind::Trader));
    assert_eq!(
        culture::city_bonus(&g, c, culture::CityBonusKind::ForeignTradeGold),
        200
    );
    let p = person(&mut g, "john_spilsbury", PlotId(65));
    activate(&r, &mut g, p, Target::City(c));
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().resources[ResourceKind::Toys],
        1
    );
    assert_eq!(c6_sim::query::luxury_amenities(&r, &g, c), 1);
    let p = person(&mut g, "adam_smith", PlotId(65));
    let gold = g.players.get(PlayerId(0)).unwrap().gold.cents();
    activate(&r, &mut g, p, Target::City(c));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().governor_titles, 1);
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().gold.cents(),
        gold + 50000
    );
}
#[test]
fn boosts_randomness_uses_gameplay_only_and_science_adjacency_counts_actual_tiles() {
    let (r, mut g, c) = fixture();
    let p = person(&mut g, "aryabhata", PlotId(65));
    let before = g.rng.clone();
    activate(&r, &mut g, p, Target::City(c));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().boosted_techs.len(), 3);
    assert_ne!(g.rng.gameplay, before.gameplay);
    assert_eq!(g.rng.map, before.map);
    assert_eq!(g.rng.policy, before.policy);
    let p = person(&mut g, "galileo_galilei", PlotId(65));
    let neighbors = g.board.neighbors(PlotId(65));
    for tile in neighbors.iter().take(2) {
        g.board.get_mut(*tile).unwrap().terrain = Terrain::Mountain;
    }
    activate(&r, &mut g, p, Target::Plot(PlotId(65)));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().research.overflow, 50000);
}
#[test]
fn alfred_nobel_scales_lifetime_recruitment_credit_at_activation() {
    use c6_sim::{
        Simulator,
        culture::{EmpireBonusKind, Payment},
        setup::{GameSpeed, StartEra},
    };

    let rules: std::sync::Arc<_> = stock_ruleset().into();
    for (speed, credit) in [
        (GameSpeed::Online, 5_000),
        (GameSpeed::Quick, 6_700),
        (GameSpeed::Standard, 10_000),
        (GameSpeed::Epic, 15_000),
        (GameSpeed::Marathon, 30_000),
    ] {
        let game = new_game(
            &rules,
            GameConfig {
                start_era: StartEra::Modern,
                game_speed: speed,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let mut sim = Simulator::new(rules.clone(), game).unwrap();
        let actor = sim.game.active_player;
        assert_eq!(actor, PlayerId(0));
        sim.execute(
            actor,
            c6_sim::Command::SetPolicies {
                policies: vec![PolicyKind::NativeConquest, PolicyKind::Rationalism],
            },
        )
        .unwrap();
        let settler = sim
            .game
            .units
            .iter()
            .find_map(|(id, unit)| (unit.opening_settler_for == Some(actor)).then_some(id))
            .unwrap();
        sim.execute(
            actor,
            c6_sim::Command::FoundCity {
                settler,
                name: "Nobel's city".into(),
            },
        )
        .unwrap();
        let city = sim.game.players.get(actor).unwrap().capital.unwrap();
        let plot = sim
            .game
            .cities
            .get(city)
            .unwrap()
            .territory
            .iter()
            .copied()
            .find(|&plot| {
                let tile = sim.game.board.get(plot).unwrap();
                c6_sim::query::is_passable_land(tile)
                    && tile.district.is_none()
                    && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
            })
            .unwrap();
        let campus = sim.game.districts.insert(District {
            city,
            kind: DistrictKind::Campus,
            plot,
            ..District::default()
        });
        sim.game.board.get_mut(plot).unwrap().district = Some(campus);
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .push(campus);
        let index = person(&mut sim.game, "alfred_nobel", plot);
        sim.game
            .systems
            .culture
            .claimed
            .insert_id(c6_sim::culture::PersonDefId::AlfredNobel);
        let activate = stacking_command(Command::Activate {
            person: index,
            target: Target::District(campus),
        });
        let class = Class::Merchant;
        let current = culture::candidate(&sim.game, class).unwrap();
        let original_cost = culture::recruitment_cost(&sim.game, actor, current);
        let boosted_before = sim.game.players.get(actor).unwrap().boosted_techs.clone();
        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();

        sim.execute(actor, activate.clone()).unwrap();
        let boosted = &sim.game.players.get(actor).unwrap().boosted_techs;
        let new_boosts: Vec<_> = boosted.difference(&boosted_before).collect();
        assert_eq!(new_boosts.len(), 1);
        assert!(matches!(
            rules.technologies[&(*new_boosts[0]).into()].era,
            Era::Modern | Era::Atomic
        ));
        assert!(sim.execute(actor, activate.clone()).is_err());
        assert_eq!(
            culture::empire_bonus(&sim.game, actor, EmpireBonusKind::FreePeoplePoints),
            credit
        );
        assert_eq!(culture::candidate(&sim.game, class).unwrap().id, current.id);
        let point_cost = original_cost - credit;
        assert_eq!(
            culture::recruitment_cost(&sim.game, actor, current),
            point_cost
        );
        sim.game.systems.culture.skipped.extend(
            culture::roster()
                .iter()
                .filter(|person| {
                    person.class == class && person.era == Era::Modern && person.id != current.id
                })
                .map(|person| person.id),
        );
        let player = sim.game.players.get_mut(actor).unwrap();
        player.great_people_points.insert_class(class, point_cost);
        sim.execute(
            actor,
            stacking_command(Command::Recruit {
                class,
                payment: Payment::Points,
            }),
        )
        .unwrap();

        let next = culture::candidate(&sim.game, class).unwrap();
        assert_eq!(next.era, Era::Atomic);
        let appearance_cost = culture::recruitment_cost(&sim.game, PlayerId(1), next);
        // The Atomic candidate appeared early and keeps its Modern-era surcharge.
        sim.game.world.era = Era::Atomic;
        let snapshot = sim.snapshot_json().unwrap();
        let mut restored = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
        assert!(restored.execute(actor, activate).is_err());
        assert_eq!(
            culture::candidate(&restored.game, class).unwrap().id,
            next.id
        );
        let shortfall = appearance_cost - credit;
        assert_eq!(
            culture::recruitment_cost(&restored.game, actor, next),
            shortfall
        );
        let (gold, faith) = (20_000 + 15 * shortfall, 15_000 + 10 * shortfall);
        assert_eq!(culture::patronage_cost(&restored.game, actor, next), gold);
        assert_eq!(
            culture::faith_patronage_cost(&rules, &restored.game, actor, next),
            faith
        );
        for (payment, funds, remaining) in [
            (Payment::Gold, (gold, faith - 1), (0, faith - 1)),
            (Payment::Faith, (gold - 1, faith), (gold - 1, 0)),
        ] {
            let mut sim = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
            let player = sim.game.players.get_mut(actor).unwrap();
            player.gold.set_cents(gold - 1);
            player.faith = (faith - 1).into();
            let command = stacking_command(Command::Recruit { class, payment });
            assert!(sim.execute(actor, command.clone()).is_err());
            let player = sim.game.players.get_mut(actor).unwrap();
            player.gold.set_cents(funds.0);
            player.faith = funds.1.into();
            sim.execute(actor, command).unwrap();
            let player = sim.game.players.get(actor).unwrap();
            assert_eq!((player.gold.cents(), player.faith.hundredths()), remaining);
            assert!(sim.game.systems.culture.claimed.contains_id(next.id));
        }
    }
}

fn stock_patronage_game() -> c6_sim::Simulator {
    let rules = std::sync::Arc::new(stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    c6_sim::Simulator::new(rules, game).unwrap()
}

#[test]
fn culture_view_hides_other_players_great_people_and_preserves_rng() {
    let (rules, mut g, _) = fixture();
    let ours = person(&mut g, "euclid", PlotId(65));
    let enemy = person(&mut g, "hypatia", PlotId(66));
    g.systems.culture.people[enemy as usize].owner = PlayerId(1);
    let before = serde_json::to_string(&g).unwrap();
    let sim = c6_sim::Simulator {
        rules: rules.into(),
        game: g,
    };
    let view = sim.player_view().unwrap();
    assert_eq!(view.culture_person_ids().collect::<Vec<_>>(), [ours]);
    assert!(
        view.culture_options(culture::DecisionScope::Person(enemy))
            .is_empty()
    );
    assert_eq!(before, serde_json::to_string(&sim.game).unwrap());
}
#[test]
fn charge_used_merchant_cannot_be_turned_into_a_corporation() {
    let (r, mut g, c) = fixture();
    g.systems.culture.corporations.enabled = true;
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert(TechnologyId::Economics);
    let tile = g.board.get_mut(PlotId(65)).unwrap();
    tile.resource = Some(ResourceKind::Tea);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Industry,
        pillaged: false,
    });
    let p = person(&mut g, "marcus_licinius_crassus", PlotId(65));
    g.systems.culture.people[p as usize].activations = 1;
    g.systems.culture.people[p as usize].charges = 2;
    assert!(!culture::can_create_corporation(
        &r,
        &g,
        PlayerId(0),
        p,
        PlotId(65)
    ));
    assert_eq!(
        culture::corporation_city_bonus(&g, c, culture::IndustryBonus::Science),
        15
    );
}
#[test]
fn engine_claim_resolves_one_semantic_fact_and_queries_never_replay_it() {
    use c6_sim::engine::{Command as EngineCommand, Simulator};
    use c6_sim::systems::SystemCommand;
    let rules = std::sync::Arc::new(stock_ruleset());
    let g = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, g).unwrap();
    let actor = sim.game.active_player;
    let settler = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Settler)
        .unwrap();
    sim.execute(
        actor,
        EngineCommand::FoundCity {
            settler,
            name: "Recruitment city".into(),
        },
    )
    .unwrap();
    let candidate = culture::candidate(&sim.game, Class::Merchant).unwrap();
    let cost = culture::recruitment_cost(&sim.game, actor, candidate);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert_class(c6_sim::culture::Class::Merchant, cost);
    sim.execute(
        actor,
        EngineCommand::System(SystemCommand::Culture(Command::Recruit {
            class: Class::Merchant,
            payment: culture::Payment::Points,
        })),
    )
    .unwrap();
    let recruited = &sim.game.systems.culture.people[0];
    assert!(std::ptr::eq(recruited.definition(), candidate));
    assert!(sim.game.flow.pending_events.is_empty());
    let historical = c6_sim::research_boosts::Historical::GreatMerchantRecruited;
    assert_eq!(
        sim.game.systems.research_boosts.players[&actor].counters[&historical],
        1
    );
    let state = sim.snapshot_json().unwrap();
    let _ = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    let _ = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    assert_eq!(sim.snapshot_json().unwrap(), state);
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &state).unwrap();
    assert_eq!(
        restored.game.systems.research_boosts.players[&actor].counters[&historical],
        1
    );
}

#[test]
fn standalone_great_person_recruitment_saves_a_shared_plot_entry() {
    use c6_sim::engine::{Command as EngineCommand, Error, Simulator};

    let mut sim = stock_patronage_game();
    let actor = sim.game.active_player;
    let settler = sim
        .game
        .units
        .iter()
        .find_map(|(id, unit)| {
            (unit.owner == actor && unit.kind == UnitKind::Settler).then_some(id)
        })
        .unwrap();
    sim.execute(
        actor,
        EngineCommand::FoundCity {
            settler,
            name: "Recruitment city".into(),
        },
    )
    .unwrap();
    let before = serde_json::to_value(&sim.game.units).unwrap();
    culture::grant_person(&sim.rules, &mut sim.game, actor, Class::Writer).unwrap();
    let plot = culture::person_position(&sim.game, 0).unwrap().0;
    let snapshot = sim.snapshot_json().unwrap();
    let wire: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let units = &wire["game"]["units"];
    let order = before["last_plot_entry"].as_u64().unwrap() + 1;
    assert_eq!(units["last_plot_entry"], order);
    assert_eq!(
        units["person_plot_entries"]["0"],
        serde_json::json!({"plot": plot, "order": order})
    );
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);

    let mut displaced = wire.clone();
    displaced["game"]["units"]["person_plot_entries"]["0"]["plot"] = (plot.0 + 1).into();
    assert!(matches!(
        Simulator::from_snapshot_json(sim.rules.clone(), &displaced.to_string()),
        Err(Error::Snapshot(reason)) if reason == "invalid Great Person plot entry"
    ));
    let mut legacy = wire;
    legacy["game"]["units"]
        .as_object_mut()
        .unwrap()
        .remove("person_plot_entries");
    let restored = Simulator::from_snapshot_json(sim.rules, &legacy.to_string()).unwrap();
    assert_eq!(culture::person_position(&restored.game, 0).unwrap().0, plot);
}

#[test]
fn immutable_gpp_metadata_and_city_modifiers_use_individual_building_rates() {
    let (mut r, mut g, c) = fixture();
    let actor = PlayerId(0);
    let campus = district(&g, c, DistrictKind::Campus);
    g.districts.get_mut(campus).unwrap().buildings.extend([
        BuildingKind::Library,
        BuildingKind::University,
        BuildingKind::ResearchLab,
    ]);
    let theater = district(&g, c, DistrictKind::TheaterSquare);
    g.districts.get_mut(theater).unwrap().buildings.extend([
        BuildingKind::Amphitheater,
        BuildingKind::ArtMuseum,
        BuildingKind::BroadcastCenter,
    ]);
    let points = culture::great_people_points_per_turn(&r, &g, actor);
    assert_eq!(points[&Class::Scientist], 400);
    assert_eq!(points[&Class::Writer], 300);
    assert_eq!(points[&Class::Artist], 400);
    assert_eq!(points[&Class::Musician], 300);
    g.players.get_mut(actor).unwrap().governors.push(Governor {
        city: Some(c),
        promotions: [Promotion::Grants].into(),
        established_turn: 0,
        ..Governor::new(GovernorKind::Pingala)
    });
    let points = culture::great_people_points_per_turn(&r, &g, actor);
    assert_eq!(points[&Class::Scientist], 800);
    assert_eq!(points[&Class::Artist], 800);
    g.players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert(PolicyKind::Frescoes);
    g.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::Humanism);
    configuration_fixture::neutral_government(&mut r, &mut g, actor, [0, 0, 0, 1]);
    let points = culture::great_people_points_per_turn(&r, &g, actor);
    assert_eq!(points[&Class::Artist], 1200);
    let before = g.rng.clone();
    let _ = culture::great_people_points_per_turn(&r, &g, actor);
    assert_eq!(g.rng, before);
}

#[test]
fn great_person_point_forecasts_preserve_zero_and_missing_classes() {
    use c6_sim::modifier::recipient::{Adjustment, GreatPersonPoints, Modifier, PlayerModifier};

    let (mut rules, mut game, city) = fixture();
    let missing_city = CityId(u32::MAX);
    let missing_player = PlayerId(u32::MAX);
    let no_cities = PlayerId(1);
    assert_eq!(
        culture::city_great_people_points(&rules, &game, city)
            .into_keys()
            .collect::<Vec<_>>(),
        Class::ALL
    );
    assert!(culture::city_great_people_points(&rules, &game, missing_city).is_empty());
    assert!(culture::great_people_points_per_turn(&rules, &game, missing_player).is_empty());
    assert!(culture::great_people_points_per_turn(&rules, &game, no_cities).is_empty());
    game.players
        .get_mut(no_cities)
        .unwrap()
        .cities
        .push(missing_city);

    let policy = PolicyKind::UrbanPlanning;
    rules.policies.get_mut(policy).unwrap().modifiers = vec![Modifier::Player(
        PlayerModifier::GreatPersonPoints(Adjustment {
            conditions: vec![],
            value: GreatPersonPoints {
                class: Class::Artist,
                hundredths: 0,
            },
        }),
    )];
    let policy_owner = game.players.get_mut(no_cities).unwrap();
    policy_owner.civics.insert(CivicId::CodeOfLaws);
    policy_owner.policies.insert(policy);
    configuration_fixture::neutral_government(&mut rules, &mut game, no_cities, [0, 1, 0, 0]);
    assert_eq!(
        culture::great_people_points_per_turn(&rules, &game, no_cities),
        [(Class::Artist, 0)].into()
    );
}

#[test]
fn bologna_and_civilization_points_follow_each_districts_operational_rules() {
    use c6_sim::civilization::complete::gp_city_points;
    use c6_sim::diplomacy::{
        CityState, CityStateCategory, CityStateIdentity, citystate_great_people_bonus,
    };
    use c6_sim::production::ConstructionStatus;

    let (rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    let bologna = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    game.systems.diplomacy.city_states.clear();
    game.systems.diplomacy.city_states.insert(
        bologna,
        CityState {
            identity: CityStateIdentity::Bologna,
            category: CityStateCategory::Scientific,
            quests: Default::default(),
        },
    );
    let owner = game.players.get_mut(actor).unwrap();
    owner.envoys.insert(bologna, 3);
    owner.civilization = Some(PlayerCivilization::Major(CivilizationKind::Scotland));
    owner.leader = Some(LeaderKind::RobertTheBruce);
    game.cities.get_mut(city).unwrap().amenities_bonus = 20;

    let academy = district(&game, city, DistrictKind::Campus);
    let lavra = district(&game, city, DistrictKind::HolySite);
    let theater = district(&game, city, DistrictKind::TheaterSquare);
    let industrial_zone = district(&game, city, DistrictKind::IndustrialZone);
    game.districts
        .get_mut(academy)
        .unwrap()
        .buildings
        .install(BuildingKind::Library);
    game.districts.get_mut(lavra).unwrap().kind = DistrictKind::Lavra;
    game.districts.get_mut(lavra).unwrap().buildings.extend([
        BuildingKind::Shrine,
        BuildingKind::Temple,
        BuildingKind::MeetingHouse,
    ]);
    game.districts.get_mut(theater).unwrap().kind = DistrictKind::Acropolis;
    game.districts.get_mut(theater).unwrap().buildings.extend([
        BuildingKind::Amphitheater,
        BuildingKind::ArtMuseum,
        BuildingKind::ArchaeologicalMuseum,
        BuildingKind::BroadcastCenter,
    ]);

    let bologna_points = |game: &Game, class| citystate_great_people_bonus(game, city, class);
    let civilization_points = |game: &Game, class| gp_city_points(&rules, game, city, class);
    let local_points =
        |game: &Game, class| culture::city_great_people_points(&rules, game, city)[&class];
    for (class, bologna, civilization) in [
        (Class::Scientist, 200, 200),
        (Class::Engineer, 100, 200),
        (Class::Prophet, 400, 0),
        (Class::Writer, 200, 100),
        (Class::Artist, 200, 100),
        (Class::Musician, 100, 100),
    ] {
        assert_eq!(bologna_points(&game, class), bologna, "{class:?}");
        assert_eq!(civilization_points(&game, class), civilization, "{class:?}");
    }
    assert_eq!(local_points(&game, Class::Scientist), 600);
    assert_eq!(local_points(&game, Class::Engineer), 400);
    assert_eq!(local_points(&game, Class::Writer), 700);

    game.districts
        .get_mut(industrial_zone)
        .unwrap()
        .construction = ConstructionStatus::Placed;
    game.districts.get_mut(theater).unwrap().construction = ConstructionStatus::Placed;
    game.districts.get_mut(lavra).unwrap().pillaged = true;
    assert_eq!(bologna_points(&game, Class::Engineer), 100);
    assert_eq!(civilization_points(&game, Class::Engineer), 0);
    assert_eq!(bologna_points(&game, Class::Writer), 100);
    assert_eq!(bologna_points(&game, Class::Artist), 0);
    assert_eq!(bologna_points(&game, Class::Musician), 0);
    assert_eq!(civilization_points(&game, Class::Writer), 0);
    assert_eq!(civilization_points(&game, Class::Artist), 0);
    assert_eq!(civilization_points(&game, Class::Musician), 0);
    assert_eq!(local_points(&game, Class::Writer), 100);
    assert_eq!(local_points(&game, Class::Prophet), 200);
}

#[test]
fn building_policy_points_stack_for_operating_ancestors_and_follow_city_transfer() {
    use c6_sim::{
        modifier::recipient::{
            Adjustment, BuildingCondition, BuildingModifier, GreatPersonPoints, Modifier,
            PlayerModifier,
        },
        rules::PolicyDef,
    };

    let (mut rules, mut game, capital) = fixture();
    let actor = PlayerId(0);
    let recipient = PlayerId(1);
    let player = game.players.get_mut(recipient).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Greece));
    player.leader = rules.civilizations[CivilizationKind::Greece].default_leader;

    let mut university = rules.buildings[BuildingKind::University].clone();
    university.great_people_points.clear();
    for (key, parent, civilization) in [
        (
            BuildingKind::Madrasa,
            BuildingKind::University,
            CivilizationKind::Rome,
        ),
        (
            BuildingKind::Granary,
            BuildingKind::Madrasa,
            CivilizationKind::Rome,
        ),
        (
            BuildingKind::Sewer,
            BuildingKind::University,
            CivilizationKind::Greece,
        ),
    ] {
        rules.buildings.insert(key.into(), university.clone());
        rules.unique_content.buildings.insert(
            key.into(),
            c6_sim::civilization::UniqueBuilding {
                civilization: Some(civilization),
                leader: None,
                replaces: Some(parent.into()),
                constructible: true,
            },
        );
    }

    let [center, campus_plot] = [PlotId(90), PlotId(91)];
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: center,
        population: 4,
        territory: [center, campus_plot].into(),
        ..City::default()
    });
    game.players.get_mut(actor).unwrap().cities.push(city);
    for (kind, plot) in [
        (DistrictKind::CityCenter, center),
        (DistrictKind::Campus, campus_plot),
    ] {
        let district = game.districts.insert(District {
            city,
            kind: kind.into(),
            plot,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.district = Some(district);
    }
    game.board.get_mut(center).unwrap().city = Some(city);
    let capital_campus = district(&game, capital, DistrictKind::Campus);
    let second_campus = district(&game, city, DistrictKind::Campus);
    for campus in [capital_campus, second_campus] {
        game.districts
            .get_mut(campus)
            .unwrap()
            .buildings
            .install(BuildingKind::Granary);
    }

    let points = |hundredths, building: BuildingKind| {
        Modifier::Building(BuildingModifier::GreatPersonPoints(Adjustment {
            conditions: vec![BuildingCondition::Family(building)],
            value: GreatPersonPoints {
                class: Class::Scientist,
                hundredths,
            },
        }))
    };
    let cards = [
        (
            PolicyKind::Aesthetics,
            vec![
                points(100, BuildingKind::University),
                Modifier::Player(PlayerModifier::GreatPersonPoints(Adjustment {
                    conditions: vec![],
                    value: GreatPersonPoints {
                        class: Class::Scientist,
                        hundredths: 60,
                    },
                })),
            ],
        ),
        (
            PolicyKind::UrbanPlanning,
            vec![
                points(200, BuildingKind::Madrasa),
                points(400, BuildingKind::Sewer),
                Modifier::Player(PlayerModifier::GreatPersonPointsPercent(Adjustment {
                    conditions: vec![],
                    value: 50,
                })),
            ],
        ),
    ];
    for (key, modifiers) in cards {
        let encoded = serde_json::to_value(&modifiers).unwrap();
        assert_eq!(
            serde_json::from_value::<Vec<Modifier>>(encoded).unwrap(),
            modifiers
        );
        rules.policies.insert(
            key,
            PolicyDef {
                modifiers,
                ..PolicyDef::default()
            },
        );
        for owner in [actor, recipient] {
            game.players.get_mut(owner).unwrap().policies.insert(key);
        }
    }
    for owner in [actor, recipient] {
        configuration_fixture::neutral_government(&mut rules, &mut game, owner, [0, 2, 0, 0]);
    }
    let scientist_points = |game: &Game, owner| {
        culture::great_people_points_per_turn(&rules, game, owner)[&Class::Scientist]
    };
    assert_eq!(scientist_points(&game, actor), 1290);
    assert_eq!(scientist_points(&game, recipient), 90);

    let campus = game.districts.get_mut(capital_campus).unwrap();
    campus.buildings.set_pillaged(BuildingKind::Granary, true);
    assert_eq!(scientist_points(&game, actor), 840);
    let campus = game.districts.get_mut(capital_campus).unwrap();
    campus.buildings.set_pillaged(BuildingKind::Granary, false);
    campus.pillaged = true;
    assert_eq!(scientist_points(&game, actor), 690);
    game.districts.get_mut(capital_campus).unwrap().pillaged = false;

    c6_sim::engine::transfer_city(&rules, &mut game, city, recipient).unwrap();
    assert_eq!(scientist_points(&game, actor), 690);
    assert_eq!(scientist_points(&game, recipient), 990);
}

#[test]
fn flat_policy_points_are_settled_to_their_class() {
    let (mut rules, mut game, _) = fixture();
    let actor = PlayerId(0);
    configuration_fixture::neutral_government(&mut rules, &mut game, actor, [0, 0, 0, 1]);
    let baseline = culture::great_people_points_per_turn(&rules, &game, actor);
    let player = game.players.get_mut(actor).unwrap();
    player.civics.insert(CivicId::Mysticism);
    player.policies.insert(PolicyKind::Revelation);

    let forecast = culture::great_people_points_per_turn(&rules, &game, actor);
    culture::on_player_turn(&rules, &mut game, actor);
    let player = game.players.get(actor).unwrap();
    for class in Class::ALL {
        let delta = if class == Class::Prophet { 200 } else { 0 };
        assert_eq!(forecast[&class], baseline[&class] + delta);
        assert_eq!(
            player
                .great_people_points
                .get_class(class)
                .copied()
                .unwrap_or_default(),
            forecast[&class]
        );
    }
}

#[test]
fn mausoleum_charge_grant_and_revocation_are_explicit_and_idempotent() {
    let (r, mut g, c) = fixture();
    let p = person(&mut g, "isidore_of_miletus", PlotId(65));
    g.world
        .wonders
        .insert(WonderKind::MausoleumAtHalicarnassus, c);
    culture::refresh_people_charge_grants(&r, &mut g, PlayerId(0));
    assert_eq!(g.systems.culture.people[p as usize].charges, 3);
    assert_eq!(
        g.systems.culture.people[p as usize].charge_grants[&culture::ChargeGrantSource::Mausoleum],
        culture::ChargeGrantState::Active
    );
    culture::refresh_people_charge_grants(&r, &mut g, PlayerId(0));
    assert_eq!(g.systems.culture.people[p as usize].charges, 3);
    g.world
        .wonders
        .remove(&WonderKind::MausoleumAtHalicarnassus);
    culture::reconcile_people(&r, &mut g);
    assert_eq!(g.systems.culture.people[p as usize].charges, 2);
    assert_eq!(
        g.systems.culture.people[p as usize].charge_grants[&culture::ChargeGrantSource::Mausoleum],
        culture::ChargeGrantState::Revoked
    );
    assert!(culture::validate_state(&g).is_empty());
    let _ = r;
}

#[test]
fn reconciliation_tracks_mausoleum_ownership_and_cleans_up_spent_engineers() {
    use c6_sim::culture::{ChargeGrantSource::Mausoleum, ChargeGrantState, PersonLocation};

    let (rules, mut game, city) = fixture();
    let wonder = WonderKind::MausoleumAtHalicarnassus;
    let recipient = PlayerId(1);
    let plot = PlotId(65);
    let new_owner = person(&mut game, "filippo_brunelleschi", plot);
    let old_owner = person(&mut game, "isidore_of_miletus", plot);
    let held = person(&mut game, "james_of_st_george", plot);
    let scientist = person(&mut game, "euclid", plot);
    game.systems.culture.people[new_owner as usize].owner = recipient;
    game.systems.culture.people[held as usize].location = PersonLocation::Unplaced;
    let movement = c6_sim::MovementPoints::from_whole(4);
    culture::move_person_to(&mut game, old_owner, plot, movement);
    let effects = &mut game.systems.culture.people_effects;
    effects.person_movement_start.insert(old_owner, movement);
    effects.person_damage.insert(old_owner, 25);
    effects
        .person_waiting
        .insert(old_owner, culture::PersonWaiting::Hold);

    let person_state = |game: &Game, id: u32| {
        let person = &game.systems.culture.people[id as usize];
        (
            person.charges,
            person.charge_grants.get(&Mausoleum).copied(),
        )
    };
    let original = [new_owner, old_owner, held, scientist].map(|id| person_state(&game, id).0);
    game.world.wonders.insert(wonder, city);
    culture::reconcile_people(&rules, &mut game);
    assert_eq!(person_state(&game, new_owner), (original[0], None));
    assert_eq!(
        person_state(&game, old_owner),
        (original[1] + 1, Some(ChargeGrantState::Active))
    );
    assert_eq!(
        person_state(&game, held),
        (original[2] + 1, Some(ChargeGrantState::Active))
    );
    assert_eq!(person_state(&game, scientist), (original[3], None));

    game.systems.culture.people[old_owner as usize].charges = 1;
    c6_sim::engine::transfer_city(&rules, &mut game, city, recipient).unwrap();
    let mut game: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
    let rng = game.rng.clone();
    culture::reconcile_people(&rules, &mut game);
    assert_eq!(
        person_state(&game, old_owner),
        (0, Some(ChargeGrantState::Revoked))
    );
    assert_eq!(
        game.systems.culture.people[old_owner as usize].location,
        PersonLocation::Retired
    );
    assert_eq!(
        person_state(&game, held),
        (original[2], Some(ChargeGrantState::Revoked))
    );
    assert_eq!(
        game.systems.culture.people[held as usize].location,
        PersonLocation::Unplaced
    );
    assert_eq!(
        person_state(&game, new_owner),
        (original[0] + 1, Some(ChargeGrantState::Active))
    );
    let effects = &game.systems.culture.people_effects;
    assert!(!effects.person_movement_start.contains_key(&old_owner));
    assert!(!effects.person_damage.contains_key(&old_owner));
    assert!(!effects.person_recovery_blocked.contains(&old_owner));
    assert!(!effects.person_waiting.contains_key(&old_owner));
    assert!(serde_json::to_value(&game.units).unwrap()["person_plot_entries"].is_null());
    assert_eq!(game.rng, rng);

    game.world.pillaged_wonders.insert(wonder);
    culture::reconcile_people(&rules, &mut game);
    assert_eq!(
        person_state(&game, new_owner),
        (original[0], Some(ChargeGrantState::Revoked))
    );
    game.world.pillaged_wonders.remove(&wonder);
    culture::reconcile_people(&rules, &mut game);
    assert_eq!(
        person_state(&game, new_owner),
        (original[0] + 1, Some(ChargeGrantState::Active))
    );

    game.world.wonders.remove(&wonder);
    game.players.get_mut(recipient).unwrap().alive = false;
    culture::reconcile_people(&rules, &mut game);
    assert_eq!(
        person_state(&game, new_owner),
        (0, Some(ChargeGrantState::Revoked))
    );
    assert_eq!(
        game.systems.culture.people[new_owner as usize].location,
        PersonLocation::Retired
    );
    assert_eq!(person_state(&game, scientist), (original[3], None));
    let saved = serde_json::to_vec(&game).unwrap();
    culture::reconcile_people(&rules, &mut game);
    assert_eq!(serde_json::to_vec(&game).unwrap(), saved);
}

#[test]
fn culture_options_use_observed_local_targets_and_work_locks() {
    use c6_sim::{action_space::Availability, engine};
    let (rules, mut game, city) = fixture();
    let theater = district(&game, city, DistrictKind::TheaterSquare);
    game.districts
        .get_mut(theater)
        .unwrap()
        .buildings
        .extend([BuildingKind::Amphitheater, BuildingKind::ArtMuseum]);
    let homer = person(&mut game, "homer", PlotId(65));
    let galileo = person(&mut game, "galileo_galilei", PlotId(65));
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .great_people_points
        .insert_class(c6_sim::culture::Class::Writer, 1_000_000);
    game.systems.culture.works.push(culture::Work {
        name: "Locked sculpture".into(),
        creator: "donatello".into(),
        kind: WorkKind::Art(culture::ArtKind::Sculpture),
        era: Era::Renaissance,
        origin: PlayerId(0),
        location: Slot {
            city,
            owner: BuildingKind::ArtMuseum.into(),
            index: 0,
        }
        .into(),
    });
    game.systems.culture.work_created_turn.insert(0, game.turn);
    let known = game
        .board
        .ids()
        .map(|id| (id, game.board.get(id).unwrap().clone()))
        .collect();
    game.players.get_mut(PlayerId(0)).unwrap().known_plots = known;
    game.systems
        .culture
        .people_effects
        .races
        .get_mut(&Class::Writer)
        .unwrap()
        .reservation = Some(PlayerId(0));
    let before = serde_json::to_value(&game).unwrap();
    let mut sim = engine::Simulator {
        rules: rules.into(),
        game,
    };
    let view = sim.player_view().unwrap();
    let allows = |order| view.allows(&stacking_command(order)).unwrap();
    for scope in view.culture_scopes() {
        for choice in view.culture_options(scope) {
            assert_eq!(
                view.culture_availability(&choice.command),
                Some(choice.availability.clone())
            );
            assert!(allows(choice.command.clone()));
            if choice.availability == Availability::Known {
                culture::validate(&sim.rules, &sim.game, PlayerId(0), &choice.command)
                    .unwrap_or_else(|e| panic!("{:?}: {e}", choice.command));
            }
        }
    }

    assert!(allows(Command::Recruit {
        class: Class::Writer,
        payment: culture::Payment::Points
    }));
    assert!(allows(Command::Pass {
        class: Class::Writer
    }));
    assert!(allows(Command::Activate {
        person: homer,
        target: Target::Slot(Slot {
            city,
            owner: BuildingKind::Amphitheater.into(),
            index: 0
        })
    }));
    assert!(allows(Command::Activate {
        person: galileo,
        target: Target::Plot(PlotId(65))
    }));
    assert!(!allows(Command::Activate {
        person: galileo,
        target: Target::Plot(PlotId(64))
    }));
    let move_work = Command::MoveWork {
        work: 0,
        to: Slot {
            city,
            owner: BuildingKind::Palace.into(),
            index: 0,
        },
    };
    assert!(!allows(move_work.clone()));
    assert_eq!(before, serde_json::to_value(&sim.game).unwrap());
    sim.game.turn += 10;
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&stacking_command(move_work))
            .unwrap()
    );
}

#[test]
fn culture_options_target_visible_city_state_district_without_private_buildings() {
    use c6_sim::action_space::Availability;
    let (rules, mut game, _) = fixture();
    let owner = PlayerId(3);
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot: PlotId(14),
        territory: [PlotId(14), PlotId(15)].into(),
        ..City::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(city);
    game.board.get_mut(PlotId(14)).unwrap().owner = Some(owner);
    game.board.get_mut(PlotId(14)).unwrap().city = Some(city);
    let harbor = game.districts.insert(District {
        city,
        kind: DistrictKind::Harbor,
        plot: PlotId(15),
        buildings: [BuildingKind::Lighthouse].into(),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(harbor);
    let plot = game.board.get_mut(PlotId(15)).unwrap();
    plot.owner = Some(owner);
    plot.terrain = Terrain::Coast;
    plot.district = Some(harbor);
    let perry = person(&mut game, "matthew_perry", PlotId(15));
    let known = game
        .board
        .ids()
        .map(|id| (id, game.board.get(id).unwrap().clone()))
        .collect();
    let player = game.players.get_mut(PlayerId(0)).unwrap();
    player.known_plots = known;
    player.met.insert(owner);
    let sim = c6_sim::Simulator {
        rules: rules.into(),
        game,
    };
    let view = sim.player_view().unwrap();
    assert!(view.known_player(owner).is_some());
    assert!(view.owned_district(harbor).is_none());
    let command = Command::Activate {
        person: perry,
        target: Target::District(harbor),
    };
    assert!(
        view.culture_options(culture::DecisionScope::Person(perry))
            .iter()
            .any(|choice| choice.availability == Availability::Known && choice.command == command)
    );
    culture::validate(&sim.rules, &sim.game, PlayerId(0), &command).unwrap();
}

#[test]
fn borrowed_transfer_uses_a_linked_prophets_unit_charge() {
    use c6_sim::engine::Simulator;

    let (rules, mut game, city) = fixture();
    let actor = game.active_player;
    let origin = game.cities.get(city).unwrap().plot;
    let city = add_stacking_city(&mut game, actor, PlotId(90));
    let unit = stacking_unit(&mut game, actor, UnitKind::GreatProphet, origin);
    let id = person(&mut game, "confucius", origin);
    let prophet = &mut game.systems.culture.people[id as usize];
    prophet.location = culture::PersonLocation::Unit(unit);
    prophet.charges = 0;
    remember_stacking_map(&mut game, actor);

    let sim = Simulator {
        rules: rules.into(),
        game,
    };
    let order = Command::TransferPerson { person: id, city };
    let command = stacking_command(order.clone());
    let view = sim.player_view().unwrap();
    assert!(view.action_space().unwrap().contains(&command));
    assert!(view.allows(&command).unwrap());
    assert!(
        view.culture_options(culture::DecisionScope::Person(id))
            .iter()
            .any(|choice| choice.command == order)
    );
    sim.validate(actor, &command).unwrap();
}

#[test]
fn hostile_entry_retreats_linked_prophet_and_mobile_person_without_capture() {
    let (rules, mut game, city) = fixture();
    let fallback_plot = PlotId(90);
    add_retreat_city(&mut game, PlayerId(0), fallback_plot);
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let abstract_person = person(&mut game, "homer", PlotId(66));
    culture::move_person_to(
        &mut game,
        abstract_person,
        PlotId(66),
        c6_sim::MovementPoints::from_whole(4),
    );
    let prophet_person = person(&mut game, "confucius", PlotId(66));
    let prophet = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: UnitKind::GreatProphet,
        plot: PlotId(66),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(400),
        charges: 1,
        ..Unit::default()
    });
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .push(prophet);
    let p = &mut game.systems.culture.people[prophet_person as usize];
    p.charges = 0;
    p.location = culture::PersonLocation::Unit(prophet);
    game.systems
        .culture
        .claimed
        .insert_id(c6_sim::culture::PersonDefId::Confucius);
    let attacker = game.units.insert(Unit {
        owner: PlayerId(1),
        kind: UnitKind::Warrior,
        plot: PlotId(67),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(200),
        ..Unit::default()
    });
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .units
        .push(attacker);
    assert!(
        c6_sim::tactics::validate(
            &rules,
            &game,
            PlayerId(1),
            &c6_sim::tactics::Command::CaptureCivilian {
                unit: attacker,
                target: prophet
            }
        )
        .is_err()
    );
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = false;
    assert!(
        culture::on_hostile_person_entry(&rules, &mut game, PlayerId(1), PlotId(66)).is_empty()
    );
    assert_eq!(
        culture::person_position(&game, abstract_person),
        Some((PlotId(66), c6_sim::MovementPoints::from_whole(4)))
    );
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let before = game.rng.clone();
    let events = culture::on_hostile_person_entry(&rules, &mut game, PlayerId(1), PlotId(66));
    assert_eq!(events.len(), 2);
    let destination = game.cities.get(city).unwrap().plot;
    assert_eq!(
        culture::person_position(&game, abstract_person),
        Some((destination, c6_sim::MovementPoints::ZERO))
    );
    assert_eq!(
        culture::person_position(&game, prophet_person),
        Some((destination, c6_sim::MovementPoints::ZERO))
    );
    assert_eq!(
        game.systems.culture.people[prophet_person as usize].location,
        culture::PersonLocation::Unit(prophet)
    );
    assert_eq!(game.units.get(prophet).unwrap().owner, PlayerId(0));
    assert_eq!(game.units.get(prophet).unwrap().charges, 1);
    assert!(
        game.systems
            .culture
            .claimed
            .contains_id(c6_sim::culture::PersonDefId::Confucius)
    );
    let placements = serde_json::to_value(&game.units).unwrap();
    let standalone = &placements["person_plot_entries"][abstract_person.to_string()];
    let linked = &placements["plot_entries"][prophet.0.to_string()];
    assert_eq!(standalone["plot"], destination.0);
    assert_eq!(linked["plot"], destination.0);
    assert!(
        placements["person_plot_entries"]
            .get(prophet_person.to_string())
            .is_none()
    );
    assert_eq!(
        serde_json::to_value(before).unwrap(),
        serde_json::to_value(&game.rng).unwrap()
    );
    assert!(
        culture::on_hostile_person_entry(&rules, &mut game, PlayerId(1), PlotId(66)).is_empty()
    );
    game.players.get_mut(PlayerId(0)).unwrap().alive = false;
    culture::reconcile_people(&rules, &mut game);
    assert_eq!(
        game.systems.culture.people[abstract_person as usize].location,
        culture::PersonLocation::Retired
    );
    assert_eq!(
        game.systems.culture.people[prophet_person as usize].location,
        culture::PersonLocation::Retired
    );
    assert!(!game.units.contains(prophet));
    let placements = serde_json::to_value(&game.units).unwrap();
    assert!(placements.get("person_plot_entries").is_none());
}

#[test]
fn prophet_without_a_city_is_removed_and_recruited_history_survives() {
    for linked in [false, true] {
        let (rules, mut game, _) = fixture();
        game.cities = Store::new();
        game.districts = Store::new();
        game.board.cliff_edges.clear();
        for (_, player) in game.players.iter_mut() {
            player.known_cliff_edges.clear();
        }
        for plot in &mut game.board.plots {
            plot.city = None;
            plot.district = None;
            plot.owner = None;
        }
        for (_, p) in game.players.iter_mut() {
            p.cities.clear();
            p.capital = None;
        }
        game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
        let prophet = game.units.insert(Unit {
            owner: PlayerId(0),
            kind: UnitKind::GreatProphet,
            plot: PlotId(66),
            hp: 100,
            charges: 1,
            movement: c6_sim::MovementPoints::from_whole(400),
            ..Unit::default()
        });
        let settler = game.units.insert(Unit {
            owner: PlayerId(0),
            kind: UnitKind::Settler,
            plot: PlotId(67),
            hp: 100,
            ..Unit::default()
        });
        game.players
            .get_mut(PlayerId(0))
            .unwrap()
            .units
            .extend([prophet, settler]);
        let record = if linked {
            let index = person(&mut game, "confucius", PlotId(66));
            let p = &mut game.systems.culture.people[index as usize];
            p.location = culture::PersonLocation::Unit(prophet);
            p.charges = 0;
            game.systems
                .culture
                .claimed
                .insert_id(c6_sim::culture::PersonDefId::Confucius);
            Some(index)
        } else {
            None
        };
        let before = game.rng.clone();
        assert_eq!(
            culture::on_hostile_person_entry(&rules, &mut game, PlayerId(1), PlotId(66)).len(),
            1
        );
        assert!(!game.units.contains(prophet));
        assert!(
            !game
                .players
                .get(PlayerId(0))
                .unwrap()
                .units
                .contains(&prophet)
        );
        assert!(game.units.contains(settler));
        if let Some(index) = record {
            assert_eq!(
                game.systems.culture.people[index as usize].location,
                culture::PersonLocation::Retired
            );
            assert!(
                game.systems
                    .culture
                    .claimed
                    .contains_id(c6_sim::culture::PersonDefId::Confucius)
            );
        }
        assert_eq!(
            serde_json::to_value(before).unwrap(),
            serde_json::to_value(&game.rng).unwrap()
        );
    }
}

#[test]
fn giant_death_robots_reject_commanders_and_unit_effect_merge_selects_whole_xp_source() {
    let (rules, mut game, _) = fixture();
    person(&mut game, "douglas_macarthur", PlotId(65));
    let robot = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: UnitKind::GiantDeathRobot,
        plot: PlotId(65),
        hp: 100,
        ..Unit::default()
    });
    let armor = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: UnitKind::ModernArmor,
        plot: PlotId(65),
        hp: 100,
        ..Unit::default()
    });
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .extend([robot, armor]);
    assert_eq!(culture::military_aura(&rules, &game, armor), (5, 1));
    assert_eq!(culture::military_aura(&rules, &game, robot), (0, 0));
    let sudirman = person(&mut game, "sudirman", PlotId(65));
    assert!(
        culture::validate(
            &rules,
            &game,
            PlayerId(0),
            &Command::Activate {
                person: sudirman,
                target: Target::Unit(robot)
            }
        )
        .is_err()
    );
    let source = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: UnitKind::ModernArmor,
        plot: PlotId(66),
        hp: 100,
        ..Unit::default()
    });
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .push(source);
    let effects = &mut game.systems.culture.people_effects;
    effects.unit_movement.extend([(armor, 1), (source, 2)]);
    effects
        .unit_experience_percent
        .extend([(armor, 100), (source, 25)]);
    culture::merge_unit_effects(&mut game, armor, source, false);
    let effects = &game.systems.culture.people_effects;
    assert_eq!(effects.unit_movement.get(&armor), Some(&2));
    assert_eq!(effects.unit_experience_percent.get(&armor), Some(&100));
    assert!(!effects.unit_movement.contains_key(&source));
    assert!(!effects.unit_experience_percent.contains_key(&source));
    // A selected source with a stronger civilization bonus can have no GP XP bonus.
    culture::merge_unit_effects(&mut game, armor, source, true);
    assert!(
        !game
            .systems
            .culture
            .people_effects
            .unit_experience_percent
            .contains_key(&armor)
    );
    game.systems
        .culture
        .people_effects
        .unit_movement
        .insert(source, 1);
    game.systems
        .culture
        .people_effects
        .unit_experience_percent
        .insert(source, 50);
    game.units.remove(source);
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .retain(|&id| id != source);
    culture::reconcile_people(&rules, &mut game);
    assert!(
        !game
            .systems
            .culture
            .people_effects
            .unit_movement
            .contains_key(&source)
    );
    assert!(
        !game
            .systems
            .culture
            .people_effects
            .unit_experience_percent
            .contains_key(&source)
    );
    assert_eq!(
        game.systems
            .culture
            .people_effects
            .unit_movement
            .get(&armor),
        Some(&2)
    );
}

fn complete_great_people_project(rules: &Ruleset, game: &mut Game, city: CityId, key: ProjectKind) {
    let order = Production::Project(key);
    let cost = c6_sim::query::production_cost_in_city(rules, game, city, &order).unwrap();
    c6_sim::production::select(rules, game, city, order).unwrap();
    c6_sim::production::add(rules, game, city, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        rules,
        game,
        city,
        &mut vec![],
    ));
}

#[test]
fn unneeded_prophet_earnings_convert_during_the_next_faith_settlement() {
    use c6_sim::{
        engine::{Command as EngineCommand, Simulator},
        environment::{self, Age, Dedication},
        government::GovernmentPhase,
        systems::SystemCommand,
    };

    let (rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    let player = game.players.get_mut(actor).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Brazil));
    player.leader = Some(LeaderKind::PedroIi);
    player.technologies.insert(TechnologyId::Astrology);
    let start_faith = player.faith.hundredths();
    let key = ProjectKind::HolySitePrayers;
    let prayer_points = 1_000;
    let holy_site_points =
        culture::great_people_points_per_turn(&rules, &game, actor)[&Class::Prophet];
    let recruit = Command::Recruit {
        class: Class::Prophet,
        payment: culture::Payment::Points,
    };

    assert!(culture::validate(&rules, &game, actor, &recruit).is_err());
    culture::on_player_turn(&rules, &mut game, actor);
    complete_great_people_project(&rules, &mut game, city, key);
    let player = game.players.get_mut(actor).unwrap();
    assert_eq!(player.faith.hundredths(), start_faith);
    assert_eq!(
        player.great_people_points[c6_sim::culture::Class::Prophet],
        holy_site_points + prayer_points
    );

    let candidate = culture::candidate(&game, Class::Prophet).unwrap();
    let cost = culture::recruitment_cost(&game, actor, candidate);
    game.players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert_class(c6_sim::culture::Class::Prophet, cost + 137);
    let mut sim = Simulator {
        rules: std::sync::Arc::new(rules),
        game,
    };
    sim.execute(
        actor,
        EngineCommand::System(SystemCommand::Culture(recruit)),
    )
    .unwrap();
    assert!(culture::candidate(&sim.game, Class::Prophet).is_some());
    let player = sim.game.players.get(actor).unwrap();
    let banked = 137 + cost / 5;
    assert_eq!(
        player.great_people_points[c6_sim::culture::Class::Prophet],
        banked
    );
    assert_eq!(player.faith.hundredths(), start_faith);

    let era = sim.game.systems.environment.eras.entry(actor).or_default();
    era.age = Age::Golden;
    era.dedications.insert(Dedication::Exodus);
    sim.game = serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap();
    culture::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert_eq!(
        sim.game.players.get(actor).unwrap().faith.hundredths(),
        start_faith + holy_site_points + prayer_points
    );
    environment::on_player_turn(&sim.rules, &mut sim.game, actor);
    complete_great_people_project(&sim.rules, &mut sim.game, city, key);
    let player = sim.game.players.get_mut(actor).unwrap();
    let first_conversion = start_faith + holy_site_points + prayer_points + 400;
    let new_earnings = holy_site_points + prayer_points;
    assert_eq!(player.faith.hundredths(), first_conversion);
    assert_eq!(
        player.great_people_points[c6_sim::culture::Class::Prophet],
        banked + new_earnings
    );

    player.government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    culture::on_player_turn(&sim.rules, &mut sim.game, actor);
    complete_great_people_project(&sim.rules, &mut sim.game, city, key);
    let player = sim.game.players.get_mut(actor).unwrap();
    let anarchy_earnings = holy_site_points + prayer_points;
    assert_eq!(player.faith.hundredths(), first_conversion);
    assert_eq!(
        player.great_people_points[c6_sim::culture::Class::Prophet],
        banked + new_earnings + anarchy_earnings
    );

    player.government_phase = GovernmentPhase::Stable;
    culture::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert_eq!(
        sim.game.players.get(actor).unwrap().faith.hundredths(),
        first_conversion + anarchy_earnings
    );
}

#[test]
fn great_person_awards_score_actual_points_even_after_the_race_is_exhausted() {
    use c6_sim::congress::{ScoredCompetition, ScoredKind};

    let (rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    let key = ProjectKind::CampusResearchGrants;
    add_stacking_city(&mut game, PlayerId(1), PlotId(90));
    for (_, district) in game.districts.iter_mut() {
        district.pillaged = !matches!(
            district.kind,
            DistrictKind::CityCenter | DistrictKind::Campus
        );
    }
    let candidate = culture::candidate(&game, Class::Scientist).unwrap();
    let cost = culture::recruitment_cost(&game, actor, candidate);
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.insert(TechnologyId::Writing);
    player
        .great_people_points
        .insert_class(c6_sim::culture::Class::Scientist, cost);
    game.systems
        .culture
        .people_effects
        .races
        .get_mut(&Class::Scientist)
        .unwrap()
        .reservation = Some(actor);
    let pass = Command::Pass {
        class: Class::Scientist,
    };
    culture::validate(&rules, &game, actor, &pass).unwrap();
    culture::apply(&rules, &mut game, actor, pass);
    game.world.era = Era::Future;
    assert_eq!(
        culture::candidate(&game, Class::Scientist).unwrap().id,
        candidate.id
    );

    let player = game.players.get_mut(actor).unwrap();
    player
        .great_people_points
        .insert_class(c6_sim::culture::Class::Scientist, i32::MAX - 37);
    let start_faith = player.faith.hundredths();
    game.systems.congress.scored.push(ScoredCompetition {
        kind: ScoredKind::WorldsFair,
        opened: game.turn,
        deadline: game.turn + 30,
        members: vec![actor],
        scores: [(actor, 0)].into(),
        last_scored_turn: game.turn,
        resolved: false,
    });
    let mut congress = serde_json::to_value(&game.systems.congress).unwrap();
    congress["scored_discussions"] = serde_json::json!({"WorldsFair": {"Started": {"index": 0}}});
    game.systems.congress = serde_json::from_value(congress).unwrap();
    complete_great_people_project(&rules, &mut game, city, key);
    let player = game.players.get(actor).unwrap();
    assert_eq!(
        player.great_people_points[c6_sim::culture::Class::Scientist],
        i32::MAX
    );
    assert_eq!(player.faith.hundredths(), start_faith);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 0);

    game.systems.culture.claimed.insert_id(candidate.id);
    assert!(culture::candidate(&game, Class::Scientist).is_none());
    game.players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert_class(c6_sim::culture::Class::Scientist, 0);
    let converted_income =
        culture::great_people_points_per_turn(&rules, &game, actor)[&Class::Scientist];
    culture::on_player_turn(&rules, &mut game, actor);
    complete_great_people_project(&rules, &mut game, city, key);
    let player = game.players.get(actor).unwrap();
    assert_eq!(
        player.great_people_points[c6_sim::culture::Class::Scientist],
        converted_income + 1_000
    );
    assert_eq!(player.faith.hundredths(), start_faith + 1_000);
    assert_eq!(
        game.systems.congress.scored[0].scores[&actor],
        i64::from(converted_income / 100 + 10) * 1_000
    );

    culture::on_player_turn(&rules, &mut game, actor);
    let player = game.players.get(actor).unwrap();
    assert_eq!(
        player.faith.hundredths(),
        start_faith + 2_000 + converted_income
    );
}

#[test]
fn congress_can_block_recurring_and_project_points_for_a_class() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};

    let (mut rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    let class = Class::Scientist;
    let key = ProjectKind::CampusResearchGrants;
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.insert(TechnologyId::Writing);
    let government = rules
        .governments
        .get_mut(player.government.unwrap())
        .unwrap();
    government.abilities.great_people_percent = 15;
    let faith = player.faith.hundredths();
    assert!(culture::great_people_points_per_turn(&rules, &game, actor)[&class] > 0);
    game.systems.congress.active.push(Enactment {
        resolution: Resolution::Patronage,
        side: Side::B,
        target: Target::GreatPersonClass(class),
        expires: game.turn + 1,
    });

    assert_eq!(
        culture::great_people_points_per_turn(&rules, &game, actor)[&class],
        0
    );
    culture::on_player_turn(&rules, &mut game, actor);
    complete_great_people_project(&rules, &mut game, city, key);
    let player = game.players.get(actor).unwrap();
    assert_eq!(player.great_people_points.get_class(class), None);
    assert_eq!(player.faith.hundredths(), faith);
}

#[test]
fn civilian_occupancy_keeps_prophet_earnings_and_city_center_recruitment_available() {
    let (rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    let center = game.cities.get(city).unwrap().plot;
    for plot in game.board.neighbors(center) {
        game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    }
    let unit = game.units.insert(Unit {
        owner: actor,
        plot: center,
        kind: UnitKind::Builder,
        ..Unit::default()
    });
    let candidate = culture::candidate(&game, Class::Prophet).unwrap();
    let cost = culture::recruitment_cost(&game, actor, candidate);
    let player = game.players.get_mut(actor).unwrap();
    player.units.push(unit);
    player
        .great_people_points
        .insert_class(c6_sim::culture::Class::Prophet, cost);
    let starting_faith = player.faith.hundredths();
    let recurring = culture::great_people_points_per_turn(&rules, &game, actor)[&Class::Prophet];
    let recruit = Command::Recruit {
        class: Class::Prophet,
        payment: culture::Payment::Points,
    };
    culture::on_player_turn(&rules, &mut game, actor);
    let player = game.players.get(actor).unwrap();
    assert_eq!(player.faith.hundredths(), starting_faith);
    assert_eq!(
        player.great_people_points[c6_sim::culture::Class::Prophet],
        cost + recurring
    );
    culture::validate(&rules, &game, actor, &recruit).unwrap();
    assert_eq!(
        culture::apply(&rules, &mut game, actor, recruit),
        ["culture action completed"]
    );
    assert_eq!(game.units.get(unit).unwrap().plot, center);
    assert_eq!(culture::person_position(&game, 0).unwrap().0, center);
}
