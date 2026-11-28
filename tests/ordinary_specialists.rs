use crate::owner_activation::next_activation;
use c6_sim::action_space::resolves;
use c6_sim::city_economy::FoodBank;
use c6_sim::model::DistrictKind;
use c6_sim::{
    city_economy::{self as economy, BorderCulture, Command as Economy},
    engine::{Command, Simulator},
    ids::*,
    model::*,
    modifier::YieldChannel,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility::refresh_visibility,
    yields::Yields,
};
use std::sync::Arc;

fn y(food: i32, production: i32, gold: i32, science: i32, culture: i32, faith: i32) -> Yields {
    Yields {
        food,
        production,
        gold,
        science,
        culture,
        faith,
    }
}
fn fixture() -> (Simulator, PlayerId, CityId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let c = sim.game.cities.get_mut(city).unwrap();
    c.population = 12;
    c.food = FoodBank::from_hundredths(10000);
    c.housing_bonus = 30;
    c.amenities_bonus = 0;
    let amenities = c6_sim::query::amenities(&sim.rules, &sim.game, city);
    sim.game.cities.get_mut(city).unwrap().amenities_bonus = -amenities;
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    (sim, actor, city)
}
fn district(
    sim: &mut Simulator,
    city: CityId,
    kind: DistrictKind,
    buildings: &[&str],
) -> DistrictId {
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| sim.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let id = sim.game.districts.insert(District {
        city,
        kind,
        plot,
        buildings: buildings.iter().map(|k| (*k).into()).collect(),
        ..Default::default()
    });
    sim.game.board.get_mut(plot).unwrap().district = Some(id);
    sim.game.cities.get_mut(city).unwrap().districts.push(id);
    c6_sim::fortifications::initialize_district(&sim.rules, &mut sim.game, id);
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    id
}
fn assign(sim: &mut Simulator, actor: PlayerId, city: CityId, district: DistrictId, count: u32) {
    let rng = sim.game.rng.clone();
    sim.execute(
        actor,
        Command::System(SystemCommand::CityEconomy(Economy::AssignSpecialists {
            city,
            district,
            count,
        })),
    )
    .unwrap();
    assert_eq!(sim.game.rng, rng, "specialist assignment consumes no RNG");
}
fn specialist_count(sim: &Simulator, city: CityId, district: DistrictId) -> u32 {
    sim.game
        .systems
        .city_economy
        .cities
        .get(&city)
        .and_then(|s| s.specialists.get(&district))
        .copied()
        .unwrap_or(0)
}
fn choose_required(sim: &mut Simulator, actor: PlayerId) {
    for _ in 0..20 {
        let view = sim.player_view().unwrap();
        let Some(c) = view
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|c| view.obligations().iter().any(|need| resolves(need, c)))
        else {
            return;
        };
        sim.execute(actor, c).unwrap();
    }
    panic!("required choices did not settle");
}

#[test]
fn automatic_jobs_follow_focus_and_locks_and_resume_when_override_is_cleared() {
    let (mut sim, actor, city) = fixture();
    let campus = district(
        &mut sim,
        city,
        DistrictKind::Campus,
        &["library", "university"],
    );
    let district_plot = sim.game.districts.get(campus).unwrap().plot;
    let center = sim.game.cities.get(city).unwrap().plot;
    let worked: Vec<_> = c6_sim::query::workable_plots_with_rules(&sim.rules, &sim.game, city)
        .into_iter()
        .filter(|plot| *plot != center)
        .take(2)
        .collect();
    assert_eq!(worked.len(), 2);
    let c = sim.game.cities.get_mut(city).unwrap();
    c.population = 2;
    c.focus = CitizenFocus::Balanced;
    let territory = [center, district_plot, worked[0], worked[1]].into();
    let previous = std::mem::replace(&mut c.territory, territory);
    for plot in previous.difference(&c.territory) {
        sim.game.board.get_mut(*plot).unwrap().owner = None;
    }
    for &plot in &worked {
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            terrain: Terrain::Plains,
            owner: Some(actor),
            ..Default::default()
        };
    }
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    assert_eq!(economy::citizen_tiles(&sim.rules, &sim.game, city), worked);
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city),
        Yields::ZERO
    );

    sim.execute(
        actor,
        Command::SetCitizenFocus {
            city,
            focus: CitizenFocus::Science,
        },
    )
    .unwrap();
    assert!(sim.game.cities.get(city).unwrap().worked_plots.is_empty());
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        400
    );
    sim.execute(
        actor,
        Command::System(SystemCommand::CityEconomy(Economy::LockTile {
            city,
            plot: worked[1],
            locked: true,
        })),
    )
    .unwrap();
    assert_eq!(
        economy::citizen_tiles(&sim.rules, &sim.game, city),
        [worked[1]]
    );
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        200
    );

    let c = sim.game.cities.get_mut(city).unwrap();
    c.population = 5;
    c.food = FoodBank::from_hundredths(2500);
    c.amenities_bonus = 0;
    let amenities = c6_sim::query::amenities(&sim.rules, &sim.game, city);
    sim.game.cities.get_mut(city).unwrap().amenities_bonus = -amenities;
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    let automatic = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
    assert_eq!(
        economy::citizen_tiles(&sim.rules, &sim.game, city),
        [worked[1], worked[0]]
    );
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        400
    );
    let zero = Economy::AssignSpecialists {
        city,
        district: campus,
        count: 0,
    };
    let command = Command::System(SystemCommand::CityEconomy(zero));
    let view = sim.player_view().unwrap();
    assert!(view.city_economy_options(city).contains(&command));
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command)
    );
    assign(&mut sim, actor, city, campus, 0);
    assert!(sim.validate(actor, &command).is_err());
    let explicit = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
    assert_eq!(explicit - automatic, y(0, 0, 100, -400, 0, 0));

    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for pillaged in [true, false] {
        sim.game.districts.get_mut(campus).unwrap().pillaged = pillaged;
        economy::assign_citizens(&sim.rules, &mut sim.game, city);
        assert_eq!(
            sim.game.systems.city_economy.cities[&city]
                .specialists
                .get(&campus),
            Some(&0)
        );
    }
    assert_eq!(
        c6_sim::query::city_yields(&sim.rules, &sim.game, city),
        explicit
    );
    let food = sim.game.cities.get(city).unwrap().food;
    economy::advance_growth(&sim.rules, &mut sim.game, city, explicit.food);
    assert_eq!(
        sim.game.cities.get(city).unwrap().food.raw_q8() - food.raw_q8(),
        FoodBank::from_hundredths(explicit.food).raw_q8() - 5 * 2 * 256
    );

    sim.game.districts.get_mut(campus).unwrap().pillaged = true;
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    let command = Command::System(SystemCommand::CityEconomy(
        Economy::ClearSpecialistAssignment {
            city,
            district: campus,
        },
    ));
    let view = sim.player_view().unwrap();
    assert!(view.city_economy_options(city).contains(&command));
    assert!(view.allows(&command).unwrap());
    assert!(view.action_space().unwrap().contains(&command));
    sim.execute(actor, command.clone()).unwrap();
    assert!(sim.validate(actor, &command).is_err());
    assert!(
        !sim.game.systems.city_economy.cities[&city]
            .specialists
            .contains_key(&campus)
    );
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city),
        Yields::ZERO
    );
    sim.game.districts.get_mut(campus).unwrap().pillaged = false;
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    assert_eq!(
        c6_sim::query::city_yields(&sim.rules, &sim.game, city),
        automatic
    );
}

#[test]
fn seven_chains_execute_all_assigned_counts_and_tier_three_additions() {
    for (kind, chain, base, bonus) in [
        (
            DistrictKind::Campus,
            ["library", "university", "research_lab"],
            y(0, 0, 0, 200, 0, 0),
            y(0, 0, 0, 100, 0, 0),
        ),
        (
            DistrictKind::HolySite,
            ["shrine", "temple", "cathedral"],
            y(0, 0, 0, 0, 0, 200),
            y(0, 0, 0, 0, 0, 100),
        ),
        (
            DistrictKind::TheaterSquare,
            ["amphitheater", "art_museum", "broadcast_center"],
            y(0, 0, 0, 0, 200, 0),
            y(0, 0, 0, 0, 100, 0),
        ),
        (
            DistrictKind::CommercialHub,
            ["market", "bank", "stock_exchange"],
            y(0, 0, 400, 0, 0, 0),
            y(0, 0, 200, 0, 0, 0),
        ),
        (
            DistrictKind::Harbor,
            ["lighthouse", "shipyard", "seaport"],
            y(100, 0, 200, 0, 0, 0),
            y(100, 0, 0, 0, 0, 0),
        ),
        (
            DistrictKind::IndustrialZone,
            ["workshop", "factory", "coal_power_plant"],
            y(0, 200, 0, 0, 0, 0),
            y(0, 100, 0, 0, 0, 0),
        ),
        (
            DistrictKind::Encampment,
            ["barracks", "armory", "military_academy"],
            y(0, 100, 200, 0, 0, 0),
            y(0, 100, 0, 0, 0, 0),
        ),
    ] {
        let (mut sim, actor, city) = fixture();
        let d = district(&mut sim, city, kind, &chain[..2]);
        assign(&mut sim, actor, city, d, 2);
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, city),
            base.scale_percent(200),
            "{kind}"
        );
        sim.game
            .districts
            .get_mut(d)
            .unwrap()
            .buildings
            .install(chain[2].into());
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, city),
            (base + bonus).scale_percent(200)
        );
        for n in [1, 2, 3] {
            assign(&mut sim, actor, city, d, n);
            assert_eq!(
                economy::specialist_yields(&sim.rules, &sim.game, city),
                (base + bonus).scale_percent(n.max(2) as i32 * 100)
            );
        }
        sim.game
            .districts
            .get_mut(d)
            .unwrap()
            .buildings
            .set_pillaged(chain[2], true);
        economy::assign_citizens(&sim.rules, &mut sim.game, city);
        assert_eq!(specialist_count(&sim, city, d), 2);
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, city),
            (base + bonus).scale_percent(200)
        );
        sim.game
            .districts
            .get_mut(d)
            .unwrap()
            .buildings
            .set_pillaged(chain[2], false);
        economy::assign_citizens(&sim.rules, &mut sim.game, city);
        assert_eq!(
            specialist_count(&sim, city, d),
            2,
            "repair must not refill {kind}"
        );
        // The simulator operates each intact building independently of earlier tiers.
        sim.game
            .districts
            .get_mut(d)
            .unwrap()
            .buildings
            .set_pillaged(chain[0], true);
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, city),
            (base + bonus).scale_percent(200)
        );
    }
}

#[test]
fn worship_alternatives_plants_and_unique_replacements_execute() {
    for worship in [
        "gurdwara",
        "meeting_house",
        "mosque",
        "pagoda",
        "synagogue",
        "wat",
        "stupa",
        "cathedral",
        "dar_e_mehr",
    ] {
        let (mut sim, actor, city) = fixture();
        let d = district(
            &mut sim,
            city,
            DistrictKind::HolySite,
            &["shrine", "temple", worship],
        );
        assign(&mut sim, actor, city, d, 3);
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, city).faith,
            900,
            "{worship}"
        );
    }
    for plant in ["coal_power_plant", "oil_power_plant", "nuclear_power_plant"] {
        let (mut sim, actor, city) = fixture();
        let d = district(
            &mut sim,
            city,
            DistrictKind::IndustrialZone,
            &["workshop", "factory", plant],
        );
        assign(&mut sim, actor, city, d, 3);
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, city).production,
            900
        );
        let other = sim.game.cities.insert(City {
            owner: actor,
            population: 3,
            ..Default::default()
        });
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, other),
            Yields::ZERO
        );
        for alternative in ["coal_power_plant", "oil_power_plant", "nuclear_power_plant"] {
            if alternative != plant {
                assert!(
                    sim.rules.buildings[plant]
                        .mutually_exclusive_buildings
                        .contains(&alternative.into())
                );
                let rejection = c6_sim::query::can_produce(
                    &sim.rules,
                    &sim.game,
                    city,
                    &Production::Building(alternative.into()),
                )
                .unwrap_err();
                assert_eq!(rejection, "mutually exclusive building already present");
            }
        }
    }
    for (kind, buildings, expected) in [
        (
            DistrictKind::Seowon,
            vec!["library", "university"],
            y(0, 0, 0, 200, 0, 0),
        ),
        (
            DistrictKind::Cothon,
            vec!["lighthouse", "shipyard", "seaport"],
            y(200, 0, 200, 0, 0, 0),
        ),
        (
            DistrictKind::Campus,
            vec!["library", "navigation_school"],
            y(0, 0, 0, 200, 0, 0),
        ),
        (
            DistrictKind::TheaterSquare,
            vec!["marae"],
            y(0, 0, 0, 0, 200, 0),
        ),
        (
            DistrictKind::TheaterSquare,
            vec!["amphitheater", "art_museum", "film_studio"],
            y(0, 0, 0, 0, 300, 0),
        ),
    ] {
        let (mut sim, actor, city) = fixture();
        let d = district(&mut sim, city, kind, &buildings);
        assign(&mut sim, actor, city, d, 0);
        let before = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
        assign(&mut sim, actor, city, d, 1);
        let workers = 1 + economy::specialist_slots(&sim.rules, &sim.game, d).saturating_sub(2);
        assert_eq!(
            c6_sim::query::city_yields(&sim.rules, &sim.game, city) - before,
            (expected - y(0, 0, 50, 0, 0, 0)).scale_percent(workers as i32 * 100),
            "replacement city output {kind} {buildings:?}"
        );
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, city),
            expected.scale_percent(workers as i32 * 100),
            "{kind} {buildings:?}"
        );
    }
}

#[test]
fn definitions_control_custom_capacity_baseline_and_bonuses_without_name_fallback() {
    let (mut sim, actor, city) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    let mut custom = rules.districts[DistrictKind::Campus].clone();
    custom.specialist_yields = Some(y(100, 200, 300, 400, 500, 600));
    rules.districts.insert(DistrictKind::Aerodrome, custom);
    let mut building = rules.buildings["monument"].clone();
    building.district = DistrictKind::Aerodrome;
    building.specialist_slots = 7;
    building.specialist_yield_bonus = y(10, 20, 30, 40, 50, 60);
    rules.buildings.insert("custom_jobs".into(), building);
    rules
        .districts
        .get_mut(DistrictKind::Campus)
        .unwrap()
        .specialist_yields = None;
    rules.buildings.get_mut("library").unwrap().specialist_slots = 0;
    rules
        .unique_content
        .get_mut(DistrictKind::Seowon.as_str())
        .unwrap()
        .replaces = Some(DistrictKind::Harbor.as_str().into());
    let d = district(
        &mut sim,
        city,
        DistrictKind::Aerodrome,
        &["custom_jobs", "monument", "unknown"],
    );
    assert_eq!(economy::specialist_slots(&sim.rules, &sim.game, d), 7);
    assign(&mut sim, actor, city, d, 7);
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city),
        y(770, 1540, 2310, 3080, 3850, 4620)
    );
    let stock = district(
        &mut sim,
        city,
        DistrictKind::Campus,
        &["library", "university", "research_lab"],
    );
    assert_eq!(economy::specialist_slots(&sim.rules, &sim.game, stock), 0);
    let replacement = district(&mut sim, city, DistrictKind::Seowon, &["university"]);
    assign(&mut sim, actor, city, replacement, 1);
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        3280
    );
}

#[test]
fn empty_unrelated_and_incomplete_inventory_gives_no_slots() {
    let (mut sim, _, city) = fixture();
    let d = district(
        &mut sim,
        city,
        DistrictKind::Campus,
        &["monument", "unknown"],
    );
    assert_eq!(economy::specialist_slots(&sim.rules, &sim.game, d), 0);
    sim.game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("library".into());
    assert_eq!(economy::specialist_slots(&sim.rules, &sim.game, d), 1);
    sim.game.districts.get_mut(d).unwrap().pillaged = true;
    assert_eq!(economy::specialist_slots(&sim.rules, &sim.game, d), 0);
    sim.game.districts.get_mut(d).unwrap().pillaged = false;
    sim.game.districts.get_mut(d).unwrap().construction =
        c6_sim::production::ConstructionStatus::Placed;
    assert_eq!(economy::specialist_slots(&sim.rules, &sim.game, d), 0);
}

#[test]
fn marginal_city_yields_include_displaced_tiles_and_percentage_once() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};
    for (kind, buildings) in [
        (
            DistrictKind::Campus,
            vec!["library", "university", "research_lab"],
        ),
        (
            DistrictKind::Harbor,
            vec!["lighthouse", "shipyard", "seaport"],
        ),
        (
            DistrictKind::Encampment,
            vec!["stable", "armory", "military_academy"],
        ),
        (
            DistrictKind::CommercialHub,
            vec!["market", "bank", "stock_exchange"],
        ),
        (DistrictKind::HolySite, vec!["shrine", "temple", "wat"]),
        (
            DistrictKind::IndustrialZone,
            vec!["workshop", "factory", "oil_power_plant"],
        ),
        (
            DistrictKind::TheaterSquare,
            vec!["amphitheater", "archaeological_museum", "film_studio"],
        ),
    ] {
        let (mut sim, actor, city) = fixture();
        let d = district(&mut sim, city, kind, &buildings);
        sim.game.cities.get_mut(city).unwrap().population = 3;
        sim.game.cities.get_mut(city).unwrap().amenities_bonus = 0;
        let amenities = c6_sim::query::amenities(&sim.rules, &sim.game, city);
        sim.game.cities.get_mut(city).unwrap().amenities_bonus = -amenities;
        assign(&mut sim, actor, city, d, 0);
        // City modifiers apply after the specialist component, like worked tiles.
        let before = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
        let plots_before = economy::citizen_tiles(&sim.rules, &sim.game, city);
        assign(&mut sim, actor, city, d, 3);
        let plots_after = economy::citizen_tiles(&sim.rules, &sim.game, city);
        let displaced = plots_before
            .iter()
            .filter(|p| !plots_after.contains(p))
            .fold(Yields::ZERO, |sum, p| {
                sum + c6_sim::query::worked_plot_yields(&sim.rules, &sim.game, city, *p)
            });
        let component = economy::specialist_yields(&sim.rules, &sim.game, city);
        assert_eq!(
            c6_sim::query::city_yields(&sim.rules, &sim.game, city) - before,
            component - displaced,
            "{kind}"
        );
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .modifiers
            .push(Modifier {
                target: Target::City,
                condition: Condition::Always,
                effect: Effect::YieldPercent(y(100, 100, 100, 100, 100, 100)),
            });
        let assigned = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
        assign(&mut sim, actor, city, d, 0);
        let unassigned = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
        assert_eq!(
            assigned - unassigned,
            (component - displaced).scale_percent(200),
            "{kind}"
        );
    }
}

#[test]
fn observed_choices_match_authoritative_validation_and_reject_atomically_without_rng() {
    let (mut sim, actor, city) = fixture();
    let d = district(
        &mut sim,
        city,
        DistrictKind::CommercialHub,
        &["market", "bank", "stock_exchange"],
    );
    assign(&mut sim, actor, city, d, 2);
    let rng = sim.game.rng.clone();
    let choices = sim.player_view().unwrap().city_economy_options(city);
    for count in 0..=4 {
        let e = Economy::AssignSpecialists {
            city,
            district: d,
            count,
        };
        let command = Command::System(SystemCommand::CityEconomy(e));
        assert_eq!(
            choices.contains(&command),
            sim.validate(actor, &command).is_ok(),
            "{count}"
        );
        if count == 2 || count == 4 {
            let before = sim.snapshot_json().unwrap();
            assert!(sim.execute(actor, command).is_err());
            assert_eq!(sim.snapshot_json().unwrap(), before);
        }
    }
    let other = sim.game.players.ids().find(|p| *p != actor).unwrap();
    assert!(
        economy::validate(
            &sim.rules,
            &sim.game,
            other,
            &Economy::AssignSpecialists {
                city,
                district: d,
                count: 1
            }
        )
        .is_err()
    );
    let mut foreign = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    foreign.game.active_player = other;
    let view = foreign.player_view().unwrap();
    assert!(view.city_economy_state(city).is_none());
    assert!(view.owned_district(d).is_none());
    assert!(view.city_economy_options(city).is_empty());
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn full_reassignment_caps_locks_by_fresh_capacity_and_removes_missing_districts() {
    let (mut sim, actor, city) = fixture();
    let first = district(
        &mut sim,
        city,
        DistrictKind::Campus,
        &["library", "university", "research_lab"],
    );
    let second = district(
        &mut sim,
        city,
        DistrictKind::HolySite,
        &["shrine", "temple", "wat"],
    );
    let tile = economy::citizen_tiles(&sim.rules, &sim.game, city)[0];
    sim.execute(
        actor,
        Command::System(SystemCommand::CityEconomy(Economy::LockTile {
            city,
            plot: tile,
            locked: true,
        })),
    )
    .unwrap();
    assign(&mut sim, actor, city, first, 3);
    assign(&mut sim, actor, city, second, 3);
    sim.game.cities.get_mut(city).unwrap().population = 7;
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    assert_eq!(
        (
            specialist_count(&sim, city, first),
            specialist_count(&sim, city, second)
        ),
        (3, 3)
    );
    sim.game
        .districts
        .get_mut(first)
        .unwrap()
        .buildings
        .set_pillaged("research_lab", true);
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    assert_eq!(
        (
            specialist_count(&sim, city, first),
            specialist_count(&sim, city, second)
        ),
        (2, 3)
    );
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    sim.game
        .districts
        .get_mut(first)
        .unwrap()
        .buildings
        .set_pillaged("research_lab", false);
    sim.game.cities.get_mut(city).unwrap().population = 12;
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    assert_eq!(
        (
            specialist_count(&sim, city, first),
            specialist_count(&sim, city, second)
        ),
        (2, 3)
    );
    let new_owner = sim.game.players.ids().find(|p| *p != actor).unwrap();
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, new_owner).unwrap();
    assert_eq!(specialist_count(&sim, city, first), 2);
    let removed = sim.game.districts.remove(first).unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .retain(|id| *id != first);
    sim.game.board.get_mut(removed.plot).unwrap().district = None;
    c6_sim::production::district_removed(&sim.rules, &mut sim.game, first, &removed);
    economy::reconcile(&sim.rules, &mut sim.game);
    assert_eq!(specialist_count(&sim, city, first), 0);
    assert_eq!(specialist_count(&sim, city, second), 3);
}

#[test]
fn specialist_bonus_is_independent_of_powered_flat_building_yields() {
    for (kind, chain) in [
        (
            DistrictKind::Campus,
            ["library", "university", "research_lab"],
        ),
        (
            DistrictKind::CommercialHub,
            ["market", "bank", "stock_exchange"],
        ),
        (
            DistrictKind::TheaterSquare,
            ["amphitheater", "art_museum", "broadcast_center"],
        ),
        (
            DistrictKind::TheaterSquare,
            ["amphitheater", "art_museum", "film_studio"],
        ),
    ] {
        let (mut sim, actor, city) = fixture();
        let d = district(&mut sim, city, kind, &chain);
        c6_sim::environment::refresh_city_power(&sim.rules, &mut sim.game, city);
        assign(&mut sim, actor, city, d, 2);
        let component = economy::specialist_yields(&sim.rules, &sim.game, city);
        let unpowered = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
        let worked_before = economy::citizen_tiles(&sim.rules, &sim.game, city)
            .into_iter()
            .fold(Yields::ZERO, |sum, p| {
                sum + c6_sim::query::worked_plot_yields(&sim.rules, &sim.game, city, p)
            });
        assert!(!c6_sim::environment::effective_power(&sim.rules, &sim.game, city).is_powered());
        let plots = sim.game.cities.get(city).unwrap().territory.clone();
        for plot in plots {
            if sim.game.board.get(plot).unwrap().district.is_none() {
                sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                    kind: "solar_farm".into(),
                    pillaged: false,
                });
            }
        }
        c6_sim::environment::refresh_city_power(&sim.rules, &mut sim.game, city);
        assert!(c6_sim::environment::effective_power(&sim.rules, &sim.game, city).is_powered());
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, city),
            component
        );
        let powered = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
        let flat = c6_sim::environment::power_building(chain[2]).1;
        let worked_after = economy::citizen_tiles(&sim.rules, &sim.game, city)
            .into_iter()
            .fold(Yields::ZERO, |sum, p| {
                sum + c6_sim::query::worked_plot_yields(&sim.rules, &sim.game, city, p)
            });
        // Keep both assertions: citizen additions stay unchanged, while the
        // existing flat powered clause executes independently of farm output.
        assert_eq!(powered - unpowered, flat + (worked_after - worked_before));
    }
}

#[test]
fn all_yields_reach_actual_turn_sinks_once_and_assignments_add_no_great_person_points() {
    let (mut sim, actor, city) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    for def in rules
        .technologies
        .values_mut()
        .chain(rules.civics.values_mut())
    {
        def.cost = 1_000_000;
    }
    let mut custom = rules.districts[DistrictKind::Campus].clone();
    custom.specialist_yields = Some(y(100, 200, 300, 400, 500, 600));
    rules.districts.insert(DistrictKind::Aerodrome, custom);
    let mut job = rules.buildings["library"].clone();
    job.district = DistrictKind::Aerodrome;
    job.yields = Yields::ZERO;
    rules.buildings.insert("all_yield_job".into(), job);
    let mut target = rules.buildings["monument"].clone();
    target.cost = 1_000_000;
    rules.buildings.insert("long_build".into(), target);
    let d = district(&mut sim, city, DistrictKind::Aerodrome, &["all_yield_job"]);
    choose_required(&mut sim, actor);
    let production = Production::Building("long_build".into());
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: production.clone(),
        },
    )
    .unwrap();
    let mut paired = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    assign(&mut paired, actor, city, d, 0);
    assign(&mut sim, actor, city, d, 1);
    assert_eq!(
        c6_sim::query::city_yields(&sim.rules, &sim.game, city)
            - c6_sim::query::city_yields(&paired.rules, &paired.game, city),
        y(100, 200, 250, 400, 500, 600)
    );
    let tech = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .research
        .selected
        .clone()
        .unwrap();
    let civic = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .civic_research
        .selected
        .clone()
        .unwrap();
    next_activation(&mut sim, actor);
    next_activation(&mut paired, actor);
    let a = sim.game.players.get(actor).unwrap();
    let b = paired.game.players.get(actor).unwrap();
    assert_eq!(a.gold.cents() - b.gold.cents(), 250);
    assert_eq!(a.faith.hundredths() - b.faith.hundredths(), 600);
    assert_eq!(a.research.invested(&tech) - b.research.invested(&tech), 400);
    assert_eq!(
        a.civic_research.invested(&civic) - b.civic_research.invested(&civic),
        500
    );
    assert_eq!(a.great_people_points, b.great_people_points);
    let a = sim.game.cities.get(city).unwrap();
    let b = paired.game.cities.get(city).unwrap();
    assert_eq!(a.food.raw_q8() - b.food.raw_q8(), 256);
    assert_eq!(
        a.production_bank.invested(&production) - b.production_bank.invested(&production),
        200
    );
    let border_culture = |game: &Game| {
        let state = &game.systems.city_economy.cities[&city];
        let spent = (0..state.culture_tiles)
            .map(|claimed| economy::border_culture_threshold_for_game(game, claimed))
            .map(|cost| BorderCulture::from_hundredths(cost).raw_q8())
            .sum::<i64>();
        state.border_culture.raw_q8() + spent
    };
    assert_eq!(
        border_culture(&sim.game) - border_culture(&paired.game),
        BorderCulture::from_hundredths(500).raw_q8()
    );
}

#[test]
fn tier_three_completion_preserves_opening_science_snapshot() {
    let (mut sim, actor, city) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    for def in rules
        .technologies
        .values_mut()
        .chain(rules.civics.values_mut())
    {
        def.cost = 1_000_000;
    }
    rules
        .buildings
        .get_mut("research_lab")
        .unwrap()
        .requirements = Default::default();
    let d = district(
        &mut sim,
        city,
        DistrictKind::Campus,
        &["library", "university"],
    );
    assign(&mut sim, actor, city, d, 2);
    choose_required(&mut sim, actor);
    let target = Production::Building("research_lab".into());
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: target.clone(),
        },
    )
    .unwrap();
    let cost =
        c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, city, &target).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    let tech = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .research
        .selected
        .clone()
        .unwrap();
    let before = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .research
        .invested(&tech);
    let frozen = c6_sim::query::city_yields(&sim.rules, &sim.game, city).science;
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        400
    );
    next_activation(&mut sim, actor);
    assert!(
        sim.game
            .districts
            .get(d)
            .unwrap()
            .building_operational("research_lab")
    );
    assert_eq!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .research
            .invested(&tech)
            - before,
        frozen
    );
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        600
    );
    assert_eq!(specialist_count(&sim, city, d), 2);
}

#[test]
fn actual_building_pillage_preserves_raw_work_until_the_owners_city_pass() {
    use c6_sim::culture::{Class, city_great_people_points};
    use c6_sim::tactics::{Command as T, PillageTarget};
    let (mut sim, owner, city) = fixture();
    let d = district(
        &mut sim,
        city,
        DistrictKind::Campus,
        &["library", "university", "research_lab"],
    );
    assign(&mut sim, owner, city, d, 1);
    sim.execute(
        owner,
        Command::SetCitizenFocus {
            city,
            focus: CitizenFocus::Science,
        },
    )
    .unwrap();
    assert_eq!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .workforce
            .as_ref()
            .unwrap()
            .ordinary_specialists[&d],
        1
    );
    for definition in Arc::make_mut(&mut sim.rules).technologies.values_mut() {
        if definition.era == Era::Ancient {
            definition.cost = 1_000_000;
        }
    }
    choose_required(&mut sim, owner);
    let research = sim
        .game
        .players
        .get(owner)
        .unwrap()
        .research
        .selected
        .clone()
        .unwrap();
    let points = city_great_people_points(&sim.rules, &sim.game, city)[&Class::Scientist];
    let attacker = sim.game.players.ids().find(|p| *p != owner).unwrap();
    sim.game.active_player = attacker;
    sim.game.diplomacy.relation_mut(attacker, owner).at_war = true;
    let plot = sim.game.districts.get(d).unwrap().plot;
    let unit = sim.game.units.insert(Unit {
        owner: attacker,
        kind: "warrior".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(attacker).unwrap().units.push(unit);
    refresh_visibility(&sim.rules, &mut sim.game);
    let rng = sim.game.rng.clone();
    sim.execute(
        attacker,
        Command::System(SystemCommand::Tactics(T::Pillage {
            unit,
            target: PillageTarget::Building("research_lab".into()),
        })),
    )
    .unwrap();
    assert_eq!(sim.game.rng, rng);
    assert_eq!(economy::specialist_slots(&sim.rules, &sim.game, d), 2);
    assert_eq!(specialist_count(&sim, city, d), 1);
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        600
    );
    assert_eq!(
        city_great_people_points(&sim.rules, &sim.game, city)[&Class::Scientist],
        points - 100
    );

    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let pre_activation_science = c6_sim::query::city_yields(&sim.rules, &sim.game, city).science;
    assert_eq!(specialist_count(&sim, city, d), 1);
    while sim.game.active_player != owner {
        let actor = sim.game.active_player;
        choose_required(&mut sim, actor);
        sim.execute(actor, Command::EndTurn).unwrap();
    }
    assert_eq!(
        sim.game
            .players
            .get(owner)
            .unwrap()
            .research
            .invested(&research),
        pre_activation_science
    );
    assert_eq!(specialist_count(&sim, city, d), 1);
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        300
    );
}

#[test]
fn actual_building_repair_keeps_the_lock_from_the_earlier_assignment_pass() {
    use c6_sim::tactics::{Command as T, PillageTarget, RepairTarget};
    let (mut sim, owner, city) = fixture();
    let d = district(
        &mut sim,
        city,
        DistrictKind::Campus,
        &["library", "university", "research_lab"],
    );
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("chemistry".into());
    assign(&mut sim, owner, city, d, 3);
    let attacker = sim.game.players.ids().find(|p| *p != owner).unwrap();
    sim.game.active_player = attacker;
    sim.game.diplomacy.relation_mut(attacker, owner).at_war = true;
    let plot = sim.game.districts.get(d).unwrap().plot;
    let unit = sim.game.units.insert(Unit {
        owner: attacker,
        kind: "warrior".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(attacker).unwrap().units.push(unit);
    refresh_visibility(&sim.rules, &mut sim.game);
    let rng = sim.game.rng.clone();
    sim.execute(
        attacker,
        Command::System(SystemCommand::Tactics(T::Pillage {
            unit,
            target: PillageTarget::Building("research_lab".into()),
        })),
    )
    .unwrap();
    assert_eq!(sim.game.rng, rng);
    assert_eq!(specialist_count(&sim, city, d), 3);
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        900
    );
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    sim.game.active_player = owner;
    choose_required(&mut sim, owner);
    sim.execute(
        owner,
        Command::SetCitizenFocus {
            city,
            focus: CitizenFocus::Culture,
        },
    )
    .unwrap();
    assert_eq!(specialist_count(&sim, city, d), 2);
    let target = RepairTarget::Building {
        district: d,
        building: "research_lab".into(),
    };
    assert!(
        c6_sim::query::can_produce(
            &sim.rules,
            &sim.game,
            city,
            &Production::Repair(target.clone())
        )
        .unwrap_err()
        .contains("occupying enemy")
    );
    sim.game.units.remove(unit).unwrap();
    sim.game
        .players
        .get_mut(attacker)
        .unwrap()
        .units
        .retain(|&id| id != unit);
    sim.execute(
        owner,
        Command::SetProduction {
            city,
            production: Production::Repair(target.clone()),
        },
    )
    .unwrap();
    let cost = c6_sim::tactics::repair_cost(&sim.rules, &sim.game, city, &target).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    next_activation(&mut sim, owner);
    assert!(
        sim.game
            .districts
            .get(d)
            .unwrap()
            .building_operational("research_lab")
    );
    assert_eq!(specialist_count(&sim, city, d), 2);
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        600
    );
}

#[test]
fn regional_plant_output_does_not_transmit_specialist_slots_or_bonuses() {
    for plant in ["oil_power_plant", "nuclear_power_plant"] {
        let (mut sim, actor, source) = fixture();
        let source_district = district(
            &mut sim,
            source,
            DistrictKind::IndustrialZone,
            &["workshop", "factory", plant],
        );
        assign(&mut sim, actor, source, source_district, 1);
        let lots: Vec<_> = sim
            .game
            .cities
            .get(source)
            .unwrap()
            .territory
            .iter()
            .copied()
            .filter(|p| sim.game.board.get(*p).unwrap().district.is_none())
            .take(2)
            .collect();
        assert_eq!(lots.len(), 2);
        let receiving = sim.game.cities.insert(City {
            owner: actor,
            founder: actor,
            plot: lots[0],
            population: 3,
            loyalty: 100,
            hp: 200,
            territory: lots.iter().copied().collect(),
            ..Default::default()
        });
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .cities
            .push(receiving);
        for plot in &lots {
            sim.game
                .cities
                .get_mut(source)
                .unwrap()
                .territory
                .remove(plot);
        }
        sim.game.board.get_mut(lots[0]).unwrap().city = Some(receiving);
        district(&mut sim, receiving, DistrictKind::CityCenter, &[]);
        let d = district(
            &mut sim,
            receiving,
            DistrictKind::IndustrialZone,
            &["workshop"],
        );
        assign(&mut sim, actor, receiving, d, 1);
        assert!(
            c6_sim::environment::regional_yields(&sim.rules, &sim.game, receiving).production
                >= 600
        );
        assert_eq!(economy::specialist_slots(&sim.rules, &sim.game, d), 1);
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, receiving).production,
            200
        );
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, source).production,
            600
        );
        let amenities = c6_sim::query::amenities(&sim.rules, &sim.game, receiving);
        sim.game.cities.get_mut(receiving).unwrap().amenities_bonus = -amenities;
        let before = c6_sim::query::city_yields(&sim.rules, &sim.game, receiving);
        assign(&mut sim, actor, receiving, d, 0);
        assert_eq!(
            (before - c6_sim::query::city_yields(&sim.rules, &sim.game, receiving)).production,
            200
        );
    }
}

#[test]
fn zero_baseline_is_an_explicit_role_and_capacity_and_yields_use_bounded_arithmetic() {
    let (mut sim, actor, city) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    rules
        .districts
        .get_mut(DistrictKind::Campus)
        .unwrap()
        .specialist_yields = Some(Yields::ZERO);
    rules
        .buildings
        .get_mut("library")
        .unwrap()
        .specialist_yield_bonus
        .science = 100;
    let d = district(&mut sim, city, DistrictKind::Campus, &["library"]);
    assign(&mut sim, actor, city, d, 1);
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        100
    );
    let rules = Arc::make_mut(&mut sim.rules);
    rules.buildings.get_mut("library").unwrap().specialist_slots = u32::MAX;
    rules
        .buildings
        .get_mut("library")
        .unwrap()
        .specialist_yield_bonus
        .science = i32::MAX;
    rules
        .buildings
        .get_mut("library")
        .unwrap()
        .specialist_yield_bonus
        .food = i32::MIN;
    sim.game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("university".into());
    assert_eq!(
        economy::specialist_slots(&sim.rules, &sim.game, d),
        u32::MAX
    );
    // Direct component boundary check; this oversized assignment is deliberately
    // outside valid Game population state and is never executed as a command.
    sim.game
        .systems
        .city_economy
        .cities
        .get_mut(&city)
        .unwrap()
        .specialists
        .insert(d, u32::MAX);
    let output = economy::specialist_yields(&sim.rules, &sim.game, city);
    assert_eq!(output.science, i32::MAX);
    assert_eq!(output.food, i32::MIN);
    let mut old_district =
        serde_json::to_value(&sim.rules.districts[DistrictKind::Campus]).unwrap();
    old_district
        .as_object_mut()
        .unwrap()
        .remove("specialist_yields");
    let old_district: c6_sim::rules::DistrictDef = serde_json::from_value(old_district).unwrap();
    assert!(old_district.specialist_yields.is_none());
    let mut old_building = serde_json::to_value(&sim.rules.buildings["library"]).unwrap();
    old_building
        .as_object_mut()
        .unwrap()
        .remove("specialist_slots");
    old_building
        .as_object_mut()
        .unwrap()
        .remove("specialist_yield_bonus");
    let old_building: c6_sim::rules::BuildingDef = serde_json::from_value(old_building).unwrap();
    assert_eq!(old_building.specialist_slots, 0);
    assert_eq!(old_building.specialist_yield_bonus, Yields::ZERO);
}

#[test]
fn actual_district_pillage_and_repairs_keep_worker_locks_separate() {
    use c6_sim::tactics::{Command as T, PillageTarget, RepairTarget};
    let (mut sim, owner, city) = fixture();
    let d = district(&mut sim, city, DistrictKind::Campus, &["library"]);
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("writing".into());
    assign(&mut sim, owner, city, d, 1);
    let attacker = sim.game.players.ids().find(|p| *p != owner).unwrap();
    sim.game.active_player = attacker;
    sim.game.diplomacy.relation_mut(attacker, owner).at_war = true;
    let plot = sim.game.districts.get(d).unwrap().plot;
    let unit = sim.game.units.insert(Unit {
        owner: attacker,
        kind: "warrior".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(attacker).unwrap().units.push(unit);
    refresh_visibility(&sim.rules, &mut sim.game);
    let rng = sim.game.rng.clone();
    for target in [
        PillageTarget::Building("library".into()),
        PillageTarget::District,
    ] {
        sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::from_whole(4);
        sim.execute(
            attacker,
            Command::System(SystemCommand::Tactics(T::Pillage { unit, target })),
        )
        .unwrap();
        assert_eq!(economy::specialist_slots(&sim.rules, &sim.game, d), 0);
        assert_eq!(specialist_count(&sim, city, d), 1);
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, city).science,
            200
        );
    }
    assert_eq!(sim.game.rng, rng);
    assert!(sim.game.districts.get(d).unwrap().pillaged);
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    sim.game.active_player = owner;
    sim.execute(
        owner,
        Command::SetCitizenFocus {
            city,
            focus: CitizenFocus::Culture,
        },
    )
    .unwrap();
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city),
        Yields::ZERO
    );
    for target in [
        RepairTarget::District(d),
        RepairTarget::Building {
            district: d,
            building: "library".into(),
        },
    ] {
        choose_required(&mut sim, owner);
        if matches!(target, RepairTarget::Building { .. }) {
            assert!(
                c6_sim::query::can_produce(
                    &sim.rules,
                    &sim.game,
                    city,
                    &Production::Repair(target.clone())
                )
                .unwrap_err()
                .contains("occupying enemy")
            );
            sim.game.units.remove(unit).unwrap();
            sim.game
                .players
                .get_mut(attacker)
                .unwrap()
                .units
                .retain(|&id| id != unit);
        }
        sim.execute(
            owner,
            Command::SetProduction {
                city,
                production: Production::Repair(target.clone()),
            },
        )
        .unwrap();
        let cost = c6_sim::tactics::repair_cost(&sim.rules, &sim.game, city, &target).unwrap();
        c6_sim::production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
        next_activation(&mut sim, owner);
        assert_eq!(specialist_count(&sim, city, d), 0);
    }
    assert_eq!(economy::specialist_slots(&sim.rules, &sim.game, d), 1);
}

fn balanced_fixture<const N: usize>(
    population: u32,
    job_yields: [Yields; N],
) -> (Simulator, PlayerId, CityId, [PlotId; N]) {
    let (mut sim, actor, city) = fixture();
    sim.game.systems.geography = Default::default();
    let c = sim.game.cities.get_mut(city).unwrap();
    c.population = population;
    let center = c.plot;
    let city_center = sim.game.board.get(center).unwrap().district;
    *sim.game.board.get_mut(center).unwrap() = Plot {
        terrain: Terrain::Grassland,
        owner: Some(actor),
        city: Some(city),
        district: city_center,
        ..Default::default()
    };
    let plots: [_; N] = c
        .territory
        .iter()
        .copied()
        .filter(|plot| *plot != center)
        .take(N)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    c.territory = std::iter::once(center).chain(plots).collect();
    let rules = Arc::make_mut(&mut sim.rules);
    for (index, (&plot, yields)) in plots.iter().zip(job_yields).enumerate() {
        let kind = format!("test_job_{index}");
        let mut resource = rules.resources["rice"].clone();
        resource.yields = yields;
        rules.resources.insert(kind.clone(), resource);
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            terrain: Terrain::Desert,
            resource: Some(kind.into()),
            owner: Some(actor),
            ..Default::default()
        };
        assert_eq!(
            c6_sim::query::worked_plot_yields(rules, &sim.game, city, plot),
            yields
        );
    }
    let balance = c6_sim::query::amenities(rules, &sim.game, city);
    sim.game.cities.get_mut(city).unwrap().amenities_bonus -= balance;
    economy::assign_citizens(rules, &mut sim.game, city);
    (sim, actor, city, plots)
}

fn lock_plot(sim: &mut Simulator, actor: PlayerId, city: CityId, plot: PlotId, locked: bool) {
    sim.execute(
        actor,
        Command::System(SystemCommand::CityEconomy(Economy::LockTile {
            city,
            plot,
            locked,
        })),
    )
    .unwrap();
}

fn job_plots_in_spiral<const N: usize>(
    sim: &Simulator,
    city: CityId,
    plots: [PlotId; N],
) -> [PlotId; N] {
    let center = sim
        .game
        .board
        .hex(sim.game.cities.get(city).unwrap().plot)
        .unwrap();
    [5, 0, 1, 2, 3, 4]
        .into_iter()
        .filter_map(|direction| sim.game.board.id_at(center.neighbor(direction)))
        .filter(|plot| plots.contains(plot))
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

fn set_job_yields(sim: &mut Simulator, jobs: [(PlotId, Yields); 3]) {
    let rules = Arc::make_mut(&mut sim.rules);
    for (plot, yields) in jobs {
        let key = sim.game.board.get(plot).unwrap().resource.as_ref().unwrap();
        rules.resources.get_mut(key.as_str()).unwrap().yields = yields;
    }
}

#[test]
fn stock_named_focuses_prioritize_their_yield_before_neutral_yields() {
    let (mut sim, actor, city, [food, production, gold, science, culture, faith]) =
        balanced_fixture(
            1,
            [
                y(300, 0, 0, 0, 0, 0),
                y(0, 700, 0, 0, 0, 0),
                y(0, 0, 1_600, 0, 0, 0),
                y(0, 0, 0, 300, 0, 0),
                y(0, 0, 0, 0, 300, 0),
                y(0, 0, 0, 0, 0, 300),
            ],
        );
    assert_eq!(
        sim.game.cities.get(city).unwrap().focus,
        CitizenFocus::Balanced
    );
    assert_eq!(economy::citizen_tiles(&sim.rules, &sim.game, city), [gold]);
    for (focus, plot) in [
        (CitizenFocus::Food, food),
        (CitizenFocus::Production, production),
        (CitizenFocus::Gold, gold),
        (CitizenFocus::Science, science),
        (CitizenFocus::Culture, culture),
        (CitizenFocus::Faith, faith),
    ] {
        sim.execute(actor, Command::SetCitizenFocus { city, focus })
            .unwrap();
        assert_eq!(
            economy::citizen_tiles(&sim.rules, &sim.game, city),
            [plot],
            "{focus:?}"
        );
    }

    // With equal favored Faith, 2 Production outranks 3 neutral Gold.
    let rules = Arc::make_mut(&mut sim.rules);
    rules.resources.get_mut("test_job_2").unwrap().yields = y(0, 0, 300, 0, 0, 300);
    rules.resources.get_mut("test_job_1").unwrap().yields = y(0, 200, 0, 0, 0, 300);
    economy::assign_citizens(rules, &mut sim.game, city);
    assert_eq!(economy::citizen_tiles(rules, &sim.game, city), [production]);
}

#[test]
fn stock_yield_controls_cycle_through_player_view_and_snapshots() {
    use YieldPreference::{Favored, Ignored, Neutral};

    let (mut sim, actor, city) = fixture();
    let order = |focus| Command::SetCitizenFocus { city, focus };
    let mut expected = CitizenYieldPreferences::default();

    for (channel, preference) in [
        (YieldChannel::Production, Favored),
        (YieldChannel::Science, Favored),
        (YieldChannel::Production, Ignored),
    ] {
        let view = sim.player_view().unwrap();
        let focus = view.owned_city(city).unwrap().focus;
        assert_eq!(focus.preferences(), expected);
        let choice = order(focus.cycle(channel));
        assert!(view.allows(&choice).unwrap());
        assert!(view.action_space().unwrap().contains(&choice));
        assert_eq!(
            view.city_economy_options(city)
                .iter()
                .filter(|command| **command == choice)
                .count(),
            1
        );

        match channel {
            YieldChannel::Production => expected.production = preference,
            YieldChannel::Science => expected.science = preference,
            _ => unreachable!(),
        }
        let rng = sim.game.rng.clone();
        sim.execute(actor, choice).unwrap();
        assert_eq!(
            sim.game.cities.get(city).unwrap().focus.preferences(),
            expected
        );
        assert_eq!(sim.game.rng, rng);
    }

    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let view = restored.player_view().unwrap();
    let focus = view.owned_city(city).unwrap().focus;
    assert_eq!(focus.preferences(), expected);
    assert_eq!(
        view.city_economy_options(city),
        sim.player_view().unwrap().city_economy_options(city)
    );

    let skipped = order(
        focus
            .cycle(YieldChannel::Culture)
            .cycle(YieldChannel::Faith),
    );
    assert!(!view.allows(&skipped).unwrap());
    assert!(!view.action_space().unwrap().contains(&skipped));
    assert!(restored.execute(actor, skipped).is_err());
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);

    let neutralize_production = order(focus.cycle(YieldChannel::Production));
    assert_eq!(neutralize_production, order(CitizenFocus::Science));
    restored.execute(actor, neutralize_production).unwrap();
    expected.production = Neutral;
    assert_eq!(
        restored.game.cities.get(city).unwrap().focus.preferences(),
        expected
    );
    assert!(
        restored
            .snapshot_json()
            .unwrap()
            .contains("\"focus\":\"Science\"")
    );
}

#[test]
fn authored_citizen_focus_choices_keep_the_named_presets() {
    let (mut sim, actor, city) = fixture();
    Arc::make_mut(&mut sim.rules).id = "authored citizen focus".into();
    sim.game.ruleset_id = sim.rules.id.clone();
    let order = |focus| Command::SetCitizenFocus { city, focus };
    let preset = order(CitizenFocus::Science);
    assert!(sim.player_view().unwrap().allows(&preset).unwrap());
    sim.execute(actor, preset).unwrap();

    let view = sim.player_view().unwrap();
    let focus = view.owned_city(city).unwrap().focus;
    assert_eq!(focus, CitizenFocus::Science);
    let choice = order(focus.cycle(YieldChannel::Food));
    assert!(!view.allows(&choice).unwrap());
    assert!(!view.city_economy_options(city).contains(&choice));
    assert!(sim.execute(actor, choice).is_err());
}

#[test]
fn stock_citizen_jobs_sum_favored_yields_and_exclude_ignored_yields() {
    let (mut sim, actor, city, [production, gold, both]) = balanced_fixture(
        1,
        [
            y(0, 400, 0, 0, 0, 0),
            y(0, 0, 800, 900, 0, 0),
            y(0, 200, 400, 0, 100, 0),
        ],
    );
    for (channel, winner) in [
        (YieldChannel::Production, production),
        (YieldChannel::Gold, gold),
        (YieldChannel::Science, gold),
        (YieldChannel::Science, both),
    ] {
        let focus = sim.game.cities.get(city).unwrap().focus.cycle(channel);
        sim.execute(actor, Command::SetCitizenFocus { city, focus })
            .unwrap();
        assert_eq!(
            economy::citizen_tiles(&sim.rules, &sim.game, city),
            [winner]
        );
    }
}

#[test]
fn stock_ignored_food_still_covers_outstanding_consumption() {
    let (sim, actor, city, plots) = balanced_fixture(2, [Yields::ZERO; 3]);
    let [production, food, locked] = job_plots_in_spiral(&sim, city, plots);
    for (fixed_food, winner) in [(200, production), (0, food)] {
        let mut sim = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        set_job_yields(
            &mut sim,
            [
                (production, y(0, 100, 0, 0, 0, 0)),
                (food, y(200, 0, 0, 0, 0, 0)),
                (locked, y(fixed_food, 100, 0, 0, 0, 0)),
            ],
        );
        lock_plot(&mut sim, actor, city, locked, true);
        for _ in 0..2 {
            let focus = sim
                .game
                .cities
                .get(city)
                .unwrap()
                .focus
                .cycle(YieldChannel::Food);
            sim.execute(actor, Command::SetCitizenFocus { city, focus })
                .unwrap();
        }
        assert_eq!(
            sim.game.cities.get(city).unwrap().focus.preferences().food,
            YieldPreference::Ignored
        );
        assert_eq!(
            economy::citizen_tiles(&sim.rules, &sim.game, city),
            [locked, winner]
        );
    }
}

#[test]
fn stock_portfolios_compare_food_crossings_and_scores_in_city_plot_order() {
    let (sim, actor, city, plots) = balanced_fixture(2, [Yields::ZERO; 3]);
    let [earlier, later, locked] = job_plots_in_spiral(&sim, city, plots);
    let job = |food, production| y(food, production, 0, 0, 0, 0);
    for (label, first, second, fixed, winner) in [
        (
            "later score replaces sufficient Food",
            job(200, 0),
            job(100, 300),
            0,
            later,
        ),
        (
            "later Food replaces a higher score",
            job(100, 300),
            job(200, 0),
            0,
            later,
        ),
        (
            "two deficits compare score",
            job(100, 0),
            job(0, 300),
            0,
            later,
        ),
        (
            "two surpluses compare score",
            job(400, 0),
            job(300, 300),
            0,
            later,
        ),
        (
            "exact score tie retains spiral order",
            job(300, 0),
            job(200, 100),
            0,
            earlier,
        ),
        (
            "fractional yields tie in whole plot units",
            job(100, 300),
            job(199, 300),
            0,
            earlier,
        ),
        (
            "fractional city deficit needs another whole Food",
            job(100, 300),
            job(200, 0),
            50,
            later,
        ),
    ] {
        let mut sim = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        set_job_yields(
            &mut sim,
            [(earlier, first), (later, second), (locked, job(fixed, 100))],
        );
        lock_plot(&mut sim, actor, city, locked, true);
        assert_eq!(
            economy::citizen_tiles(&sim.rules, &sim.game, city),
            [locked, winner],
            "{label}"
        );
    }
}

#[test]
fn stock_zero_value_work_leaves_an_unassigned_citizen_with_half_a_gold() {
    let (mut sim, actor, city, [plot]) = balanced_fixture(1, [Yields::ZERO]);
    let c = sim.game.cities.get(city).unwrap();
    assert!(c.worked_plots.is_empty());
    assert_eq!(c.workforce.as_ref().unwrap().unassigned, 1);
    let unassigned = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
    lock_plot(&mut sim, actor, city, plot, true);
    let assigned = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
    assert_eq!(unassigned - assigned, y(0, 0, 50, 0, 0, 0));
}

#[test]
fn authored_balanced_maximizes_feasible_score_after_fixed_food_loyalty_and_tile_locks() {
    let (mut sim, actor, city, [gold, silver, bronze, grain, second_grain, surplus]) =
        balanced_fixture(
            3,
            [
                y(0, 0, 6_000, 0, 0, 0),
                y(100, 0, 4_700, 0, 0, 0),
                y(100, 0, 4_200, 0, 0, 0),
                y(225, 0, 3_525, 0, 0, 0),
                y(175, 0, 3_575, 0, 0, 0),
                y(320, 0, 2_240, 0, 0, 0),
            ],
        );
    let authored_id = "authored city assignment".to_string();
    Arc::make_mut(&mut sim.rules).id = authored_id.clone();
    sim.game.ruleset_id = authored_id;
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    let tiles = |sim: &Simulator| sim.game.cities.get(city).unwrap().worked_plots.clone();
    let food = |sim: &Simulator| c6_sim::query::city_yields(&sim.rules, &sim.game, city).food;

    assert_eq!(tiles(&sim), [gold, grain, second_grain].into());
    assert_eq!(food(&sim), 600);

    let center = sim.game.cities.get(city).unwrap().plot;
    let center_district = sim.game.board.get(center).unwrap().district.unwrap();
    let buildings = &mut sim
        .game
        .districts
        .get_mut(center_district)
        .unwrap()
        .buildings;
    buildings.install("granary".into());
    buildings.install("water_mill".into());
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    assert_eq!(tiles(&sim), [gold, silver, bronze].into());
    assert_eq!(food(&sim), 600);

    sim.game.cities.get_mut(city).unwrap().loyalty = 75;
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    assert_eq!(tiles(&sim), [gold, grain, second_grain].into());
    assert_eq!(food(&sim), 600);

    lock_plot(&mut sim, actor, city, bronze, true);
    // The two best feasible choices tie at a score of 9,200; the earlier
    // ranked Gold job wins even though the other choice yields more Food.
    assert_eq!(tiles(&sim), [bronze, gold, surplus].into());
    lock_plot(&mut sim, actor, city, bronze, false);

    sim.game.cities.get_mut(city).unwrap().loyalty = 50;
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    assert_eq!(tiles(&sim), [grain, second_grain, surplus].into());
    assert_eq!(food(&sim), 560);
}

#[test]
fn balanced_keeps_explicit_specialist_counts_and_accounts_for_their_food() {
    let (mut sim, actor, city, [reserved, gold, silver, _, surplus]) = balanced_fixture(
        3,
        [
            Yields::ZERO,
            y(0, 0, 6_000, 0, 0, 0),
            y(100, 0, 4_700, 0, 0, 0),
            y(200, 0, 3_100, 0, 0, 0),
            y(300, 0, 2_100, 0, 0, 0),
        ],
    );
    Arc::make_mut(&mut sim.rules)
        .districts
        .get_mut(DistrictKind::Campus)
        .unwrap()
        .specialist_yields = Some(y(100, 0, 7_000, 200, 0, 0));
    let campus = district(
        &mut sim,
        city,
        DistrictKind::Campus,
        &["library", "university"],
    );
    assert_eq!(sim.game.districts.get(campus).unwrap().plot, reserved);

    let tiles = |sim: &Simulator| economy::citizen_tiles(&sim.rules, &sim.game, city);
    let specialist_food =
        |sim: &Simulator| economy::specialist_yields(&sim.rules, &sim.game, city).food;
    let food = |sim: &Simulator| c6_sim::query::city_yields(&sim.rules, &sim.game, city).food;
    assert_eq!(tiles(&sim), [surplus]);
    assert_eq!(specialist_food(&sim), 200);
    assert_eq!(food(&sim), 700);

    lock_plot(&mut sim, actor, city, gold, true);
    assert_eq!(tiles(&sim), [gold, surplus]);
    assert_eq!(specialist_food(&sim), 100);
    assert_eq!(food(&sim), 600);

    assign(&mut sim, actor, city, campus, 2);
    assert_eq!(tiles(&sim), [gold]);
    assert_eq!(specialist_food(&sim), 200);
    assert_eq!(food(&sim), 400);

    lock_plot(&mut sim, actor, city, gold, false);
    assert_eq!(tiles(&sim), [surplus]);
    assert_eq!(food(&sim), 700);

    assign(&mut sim, actor, city, campus, 0);
    assert_eq!(tiles(&sim), [gold, silver, surplus]);
    assert_eq!(specialist_food(&sim), 0);
    assert_eq!(food(&sim), 600);
}

#[test]
fn balanced_counts_food_from_a_production_conversion() {
    let (mut sim, actor, city, plots) = balanced_fixture(2, [Yields::ZERO; 3]);
    let [production, grain, locked] = job_plots_in_spiral(&sim, city, plots);
    set_job_yields(
        &mut sim,
        [
            (production, y(0, 200, 0, 0, 0, 0)),
            (grain, y(100, 0, 0, 0, 0, 0)),
            (locked, Yields::ZERO),
        ],
    );
    lock_plot(&mut sim, actor, city, locked, true);
    assert_eq!(
        economy::citizen_tiles(&sim.rules, &sim.game, city),
        [locked, production]
    );
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civilization = "china".into();
    player.leader = "yongle".into();
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Project("lijia_food".into()),
        },
    )
    .unwrap();
    assert_eq!(
        sim.game.cities.get(city).unwrap().worked_plots,
        [locked, production].into()
    );
    economy::assign_citizens(&sim.rules, &mut sim.game, city);
    assert_eq!(
        sim.game.cities.get(city).unwrap().worked_plots,
        [locked, grain].into()
    );
    assert_eq!(
        economy::citizen_tiles(&sim.rules, &sim.game, city),
        [locked, grain]
    );
    let yields = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
    assert_eq!(yields.food, 450);
    assert_eq!(yields.production, 0);
}

#[test]
fn meltdown_counts_stored_workers_before_fallout() {
    use c6_sim::environment::{DisasterKind, resolve_disaster};

    let (mut sim, _, city, [gold, spare, grain]) = balanced_fixture(
        2,
        [
            y(0, 0, 5_000, 0, 0, 0),
            y(0, 0, 4_000, 0, 0, 0),
            y(200, 0, 0, 0, 0, 0),
        ],
    );
    let center = sim.game.cities.get(city).unwrap().plot;
    let epicenter = sim
        .game
        .board
        .neighbors(grain)
        .into_iter()
        .find(|&plot| {
            [center, gold, spare].into_iter().all(|other| {
                sim.game
                    .board
                    .distance(plot, other)
                    .is_some_and(|distance| distance > 1)
            })
        })
        .unwrap();
    assert_eq!(
        economy::citizen_tiles(&sim.rules, &sim.game, city),
        [gold, grain]
    );
    sim.game.cities.get_mut(city).unwrap().worked_plots = [gold, spare].into();

    resolve_disaster(
        &sim.rules,
        &mut sim.game,
        DisasterKind::NuclearAccident,
        epicenter,
        3,
    );
    assert_eq!(sim.game.cities.get(city).unwrap().population, 2);
}

#[test]
fn granary_completion_reassigns_before_food_settlement() {
    let (mut sim, actor, city, [gold, silver, grain]) = balanced_fixture(
        2,
        [
            y(0, 0, 5_000, 0, 0, 0),
            y(100, 0, 3_700, 0, 0, 0),
            y(200, 0, 0, 0, 0, 0),
        ],
    );
    sim.game.cities.get_mut(city).unwrap().food = FoodBank::default();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("pottery".into());
    choose_required(&mut sim, actor);
    let production = Production::Building("granary".into());
    let cost =
        c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, city, &production).unwrap();
    sim.execute(actor, Command::SetProduction { city, production })
        .unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, city, cost).unwrap();

    let initial_yields = c6_sim::query::city_yields(&sim.rules, &sim.game, city);
    assert_eq!(initial_yields.food, 400);
    assert_eq!(
        sim.game.cities.get(city).unwrap().worked_plots,
        [gold, grain].into()
    );

    sim.execute(actor, Command::EndTurn).unwrap();
    while sim.game.active_player != actor {
        let active = sim.game.active_player;
        choose_required(&mut sim, active);
        sim.execute(active, Command::EndTurn).unwrap();
    }

    let c = sim.game.cities.get(city).unwrap();
    assert_eq!(c.population, 2);
    assert_eq!(c.food, FoodBank::default());
    assert_eq!(c.worked_plots, [gold, silver].into());
    assert_eq!(
        c6_sim::query::city_yields(&sim.rules, &sim.game, city).food,
        400
    );
}

#[test]
fn old_stock_save_reconstructs_ordinary_and_forced_specialists_once() {
    let (mut sim, owner, city) = fixture();
    let campus = district(
        &mut sim,
        city,
        DistrictKind::Campus,
        &["library", "university", "research_lab"],
    );
    assign(&mut sim, owner, city, campus, 1);
    sim.execute(
        owner,
        Command::SetCitizenFocus {
            city,
            focus: CitizenFocus::Science,
        },
    )
    .unwrap();

    let mut legacy = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    legacy.game.cities.get_mut(city).unwrap().workforce = None;
    assert_eq!(
        economy::specialist_yields(&legacy.rules, &legacy.game, city).science,
        600
    );
    let snapshot = legacy.snapshot_json().unwrap();
    let mut loaded = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let workforce = loaded
        .game
        .cities
        .get(city)
        .unwrap()
        .workforce
        .as_ref()
        .unwrap();
    assert_eq!(workforce.ordinary_specialists.get(&campus), Some(&1));
    assert_eq!(specialist_count(&loaded, city, campus), 1);
    loaded.game.districts.get_mut(campus).unwrap().pillaged = true;
    assert_eq!(
        economy::specialist_slots(&loaded.rules, &loaded.game, campus),
        0
    );
    assert_eq!(
        economy::specialist_yields(&loaded.rules, &loaded.game, city).science,
        600
    );
}

#[test]
fn authored_specialist_jobs_still_follow_current_capacity() {
    let (mut sim, owner, city) = fixture();
    Arc::make_mut(&mut sim.rules).id = "authored specialists".into();
    sim.game.ruleset_id = sim.rules.id.clone();
    let campus = district(
        &mut sim,
        city,
        DistrictKind::Campus,
        &["library", "university", "research_lab"],
    );
    assign(&mut sim, owner, city, campus, 3);
    assert!(sim.game.cities.get(city).unwrap().workforce.is_none());
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        900
    );
    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .set_pillaged("research_lab", true);
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        400
    );
}

#[test]
fn population_growth_fills_an_opening_without_releasing_a_stored_pillaged_worker() {
    let (mut sim, owner, city) = fixture();
    let campus = district(&mut sim, city, DistrictKind::Campus, &["library"]);
    let c = sim.game.cities.get_mut(city).unwrap();
    c.population = 1;
    c.food = FoodBank::default();
    assign(&mut sim, owner, city, campus, 1);
    sim.game.districts.get_mut(campus).unwrap().pillaged = true;
    economy::advance_growth(&sim.rules, &mut sim.game, city, 5_000);
    assert_eq!(sim.game.cities.get(city).unwrap().population, 2);
    assert_eq!(sim.game.cities.get(city).unwrap().worked_plots.len(), 1);
    assert_eq!(specialist_count(&sim, city, campus), 1);
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).science,
        200
    );

    sim.game.cities.get_mut(city).unwrap().food = FoodBank::default();
    economy::advance_growth(&sim.rules, &mut sim.game, city, 0);
    assert_eq!(sim.game.cities.get(city).unwrap().population, 1);
    assert_eq!(specialist_count(&sim, city, campus), 0);
    assert_eq!(sim.game.cities.get(city).unwrap().worked_plots.len(), 1);
}

#[test]
fn decommissioned_plant_leaves_a_valid_stale_workforce_until_reassignment() {
    let (mut sim, owner, city) = fixture();
    let industry = district(
        &mut sim,
        city,
        DistrictKind::IndustrialZone,
        &["workshop", "factory", "coal_power_plant"],
    );
    assign(&mut sim, owner, city, industry, 3);
    c6_sim::environment::project_completed(
        &mut sim.game,
        owner,
        city,
        "decommission_coal_power_plant",
    );
    assert_eq!(
        economy::specialist_slots(&sim.rules, &sim.game, industry),
        2
    );
    assert_eq!(specialist_count(&sim, city, industry), 3);
    assert_eq!(
        economy::specialist_yields(&sim.rules, &sim.game, city).production,
        600
    );
    let snapshot = sim.snapshot_json().unwrap();
    let mut loaded = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(specialist_count(&loaded, city, industry), 3);
    economy::assign_citizens(&loaded.rules, &mut loaded.game, city);
    assert_eq!(specialist_count(&loaded, city, industry), 2);
}

#[test]
fn both_builder_improvement_repair_commands_refresh_the_city_workforce() {
    use c6_sim::tactics::{Command as Tactical, PillageTarget};
    for legacy in [false, true] {
        let (mut sim, owner, city) = fixture();
        let campus = district(&mut sim, city, DistrictKind::Campus, &["library"]);
        assign(&mut sim, owner, city, campus, 1);
        sim.game.districts.get_mut(campus).unwrap().pillaged = true;
        let plot = economy::citizen_tiles(&sim.rules, &sim.game, city)
            .into_iter()
            .find(|&plot| c6_sim::query::is_passable_land(sim.game.board.get(plot).unwrap()))
            .unwrap();
        sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: "farm".into(),
            pillaged: true,
        });
        let builder = sim.game.units.insert(Unit {
            owner,
            kind: "builder".into(),
            plot,
            hp: 100,
            charges: 3,
            movement: c6_sim::MovementPoints::from_whole(2),
            ..Default::default()
        });
        sim.game.players.get_mut(owner).unwrap().units.push(builder);
        let command = if legacy {
            Command::RepairTile { builder }
        } else {
            Command::System(SystemCommand::Tactics(Tactical::Repair {
                unit: builder,
                target: PillageTarget::Improvement,
            }))
        };
        sim.execute(owner, command).unwrap();
        assert_eq!(
            economy::specialist_yields(&sim.rules, &sim.game, city),
            Yields::ZERO
        );
    }
}
