//! Independent public-rules profile; no native parity claim.
use c6_sim::city_economy::FoodBank;
use c6_sim::{
    civilization::{Ability, CivilizationSelection, complete, traits::Trait},
    diplomacy::{self, Terms},
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::{City, OriginalVegetation, Production, Terrain, Unit},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game_with_roster},
    systems::{CaptureDisposition, SystemCommand},
    visibility::refresh_visibility,
};
use std::sync::Arc;
const O: PlayerId = PlayerId(0);
const R: PlayerId = PlayerId(1);
fn fixture() -> (Simulator, CityId) {
    fixture_with_population(6)
}
fn fixture_with_population(population: u32) -> (Simulator, CityId) {
    let rules = Arc::new(Ruleset::stock());
    let roster =
        [("ottoman", "suleiman"), ("rome", "trajan")].map(|(c, l)| CivilizationSelection {
            civilization: c.into(),
            leader: l.into(),
        });
    let mut game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &roster,
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment.hazards.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.visible.clear();
        p.discovered.clear();
        p.known_plots.clear();
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
    for t in &mut game.board.plots {
        t.terrain = Terrain::Grassland;
        t.hills = false;
        t.feature = None;
        t.resource = None;
        t.original_vegetation = OriginalVegetation::Absent;
    }
    let mut s = Simulator { rules, game };
    found(&mut s, O, PlotId(30));
    found(&mut s, R, PlotId(200));
    let city = found(&mut s, R, PlotId(350));
    s.game.cities.get_mut(city).unwrap().population = population;
    c6_sim::city_economy::assign_citizens(&s.rules, &mut s.game, city);
    s.game.systems.religion.population.insert(city, population);
    let religion = s.game.world.religions.insert(c6_sim::model::Religion {
        founder: R,
        name: "Fixture faith".into(),
        ..Default::default()
    });
    s.game
        .cities
        .get_mut(city)
        .unwrap()
        .religion_followers
        .insert(religion, population);
    s.game
        .cities
        .get_mut(city)
        .unwrap()
        .religious_pressure
        .insert(religion, i32::try_from(population).unwrap() * 100);
    s.game.systems.religion.secular_pressure.insert(city, 0);
    s.game.active_player = O;
    (s, city)
}
fn unit(s: &mut Simulator, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = s.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn found(s: &mut Simulator, owner: PlayerId, plot: PlotId) -> CityId {
    let settler = unit(s, owner, "settler", plot);
    s.game.active_player = owner;
    refresh_visibility(&s.rules, &mut s.game);
    s.execute(
        owner,
        Command::FoundCity {
            settler,
            name: format!("City {}", plot.0),
        },
    )
    .unwrap();
    s.game.board.get(plot).unwrap().city.unwrap()
}
fn capture(s: &mut Simulator, owner: PlayerId, city: CityId) {
    let c = s.game.cities.get_mut(city).unwrap();
    c.hp = 1;
    let defender = c.owner;
    let plot = c.plot;
    // Move old captors away; this fixture models separate conquests.
    for (_, u) in s.game.units.iter_mut() {
        u.plot = PlotId(70);
    }
    let attacker = unit(s, owner, "warrior", s.game.board.neighbors(plot)[2]);
    s.game.diplomacy.relation_mut(owner, defender).at_war = true;
    s.game.active_player = owner;
    refresh_visibility(&s.rules, &mut s.game);
    s.execute(
        owner,
        Command::Attack {
            mode: AttackMode::Melee,
            attacker,
            target: AttackTarget::City(city),
        },
    )
    .unwrap();
    assert_eq!(s.game.cities.get(city).unwrap().owner, owner);
}
fn disposition(s: &mut Simulator, city: CityId, choice: CaptureDisposition) {
    s.execute(
        s.game.active_player,
        Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: choice,
        }),
    )
    .unwrap();
}
fn benefits(s: &Simulator, city: CityId) -> (i32, i32) {
    (
        complete::amenities(&s.rules, &s.game, city),
        complete::loyalty(&s.rules, &s.game, city),
    )
}
fn remove_trait(r: &mut Ruleset) {
    r.civilizations
        .get_mut("ottoman")
        .unwrap()
        .abilities
        .retain(|a| !matches!(a, Ability::Rule(Trait::GreatTurkishBombard)));
}
#[test]
fn military_capture_preserves_population_normalization_occupation_and_snapshot_rng() {
    let (mut s, city) = fixture();
    s.game.cities.get_mut(city).unwrap().food = FoodBank::from_raw_q8(3839);
    let mut loaded =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    capture(&mut s, O, city);
    capture(&mut loaded, O, city);
    assert_eq!(s.snapshot_json().unwrap(), loaded.snapshot_json().unwrap());
    let c = s.game.cities.get(city).unwrap();
    assert_eq!(c.population, 6);
    assert_eq!(c.food.raw_q8(), 0);
    assert!(!c.occupied);
    assert_eq!(c.amenities_bonus, 0);
    assert_eq!(c.religion_followers.values().sum::<u32>(), 6);
    assert_eq!(s.game.systems.religion.population[&city], 6);
    assert!(c.worked_plots.len() <= 6);
    assert_eq!(benefits(&s, city), (1, 4));
    assert!(s.game.systems.pending_captures.contains_key(&city));
    let rng = serde_json::to_value(&s.game.rng).unwrap();
    for _ in 0..3 {
        assert_eq!(benefits(&s, city), (1, 4));
    }
    assert_eq!(serde_json::to_value(&s.game.rng).unwrap(), rng);
    disposition(&mut s, city, CaptureDisposition::Keep);
    assert!(s.game.cities.get(city).unwrap().occupied);
    Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    capture(&mut s, R, city);
    assert_eq!(s.game.cities.get(city).unwrap().population, 5);
    assert_eq!(benefits(&s, city), (0, 0));
    assert!(!s.game.systems.pending_captures.contains_key(&city));
    capture(&mut s, O, city);
    assert_eq!(s.game.cities.get(city).unwrap().population, 5);
    assert_eq!(benefits(&s, city), (1, 4));
    assert_eq!(s.game.cities.get(city).unwrap().amenities_bonus, 0);
    disposition(&mut s, city, CaptureDisposition::Liberate);
    assert_eq!(s.game.cities.get(city).unwrap().owner, R);
    assert_eq!(benefits(&s, city), (0, 0));
    assert!(!s.game.cities.get(city).unwrap().occupied);
}
#[test]
fn founding_civilization_and_installed_traits_control_rewards() {
    let (mut s, city) = fixture();
    s.game.cities.get_mut(city).unwrap().founder = O;
    capture(&mut s, O, city);
    assert_eq!(s.game.cities.get(city).unwrap().population, 6);
    assert_eq!(benefits(&s, city), (0, 0));
    // Another player of the same civilization is also an Ottoman founder.
    s.game.cities.get_mut(city).unwrap().founder = R;
    s.game.players.get_mut(R).unwrap().civilization = "ottoman".into();
    assert_eq!(benefits(&s, city), (0, 0));
    s.game.players.get_mut(R).unwrap().civilization = "rome".into();
    assert_eq!(benefits(&s, city), (1, 4));
    remove_trait(Arc::make_mut(&mut s.rules));
    assert_eq!(benefits(&s, city), (0, 0));
    assert_eq!(complete::conquest_population(&s.rules, &s.game, O, 6), 5);
    // A custom civilization can install the ability without the Ottoman key.
    Arc::make_mut(&mut s.rules)
        .civilizations
        .get_mut("rome")
        .unwrap()
        .abilities
        .push(Ability::Rule(Trait::GreatTurkishBombard));
    assert_eq!(complete::conquest_population(&s.rules, &s.game, R, 6), 6);
    disposition(&mut s, city, CaptureDisposition::Keep);
    capture(&mut s, R, city);
    assert_eq!(s.game.cities.get(city).unwrap().population, 6);
    assert_eq!(benefits(&s, city), (0, 0));
    s.game.cities.get_mut(city).unwrap().founder = O;
    assert_eq!(benefits(&s, city), (1, 4));
}
fn gift(s: &mut Simulator, city: CityId, to: PlayerId) {
    let from = s.game.cities.get(city).unwrap().owner;
    s.game.diplomacy.relation_mut(from, to).at_war = false;
    s.game.players.get_mut(from).unwrap().met.insert(to);
    s.game.players.get_mut(to).unwrap().met.insert(from);
    s.game.cities.get_mut(city).unwrap().hp = 200;
    s.game.active_player = from;
    s.execute(
        from,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::Propose {
            target: to,
            give: Terms {
                cities: vec![city],
                ..Default::default()
            },
            receive: Terms::default(),
            duration: 30,
        })),
    )
    .unwrap();
    let offer = s.game.systems.diplomacy.offers.len() as u32 - 1;
    s.game.active_player = to;
    s.execute(
        to,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::Respond {
            offer,
            accept: true,
        })),
    )
    .unwrap();
    assert_eq!(s.game.cities.get(city).unwrap().owner, to);
}
fn end(s: &mut Simulator) {
    let actor = s.game.active_player;
    if s.game
        .players
        .get(actor)
        .unwrap()
        .research
        .selected
        .is_none()
    {
        s.execute(
            actor,
            Command::ChooseResearch {
                technology: "pottery".into(),
            },
        )
        .unwrap();
    }
    if s.game
        .players
        .get(actor)
        .unwrap()
        .civic_research
        .selected
        .is_none()
    {
        s.execute(
            actor,
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
            },
        )
        .unwrap();
    }
    for city in s.game.players.get(actor).unwrap().cities.clone() {
        if s.game.cities.get(city).unwrap().production.is_none() {
            s.execute(
                actor,
                Command::SetProduction {
                    city,
                    production: Production::Unit("warrior".into()),
                },
            )
            .unwrap();
        }
    }
    s.execute(actor, Command::EndTurn).unwrap();
}
#[test]
fn peaceful_transfers_apply_recurring_loyalty_and_amenity_then_remove_them() {
    let (mut s, city) = fixture();
    gift(&mut s, city, O);
    assert_eq!(benefits(&s, city), (1, 4));
    assert_eq!(s.game.cities.get(city).unwrap().population, 6);
    let mut without = Ruleset::stock();
    remove_trait(&mut without);
    assert_eq!(
        query::amenities(&s.rules, &s.game, city) - query::amenities(&without, &s.game, city),
        1
    );
    s.game.cities.get_mut(city).unwrap().set_loyalty(30);
    s.game.cities.get_mut(city).unwrap().housing_bonus = 20;
    s.game.cities.get_mut(city).unwrap().food =
        FoodBank::from_hundredths(c6_sim::city_economy::growth_threshold(6));
    for plot in s.game.cities.get(city).unwrap().territory.clone() {
        if s.game.board.get(plot).unwrap().district.is_none() {
            s.game.board.get_mut(plot).unwrap().improvement = Some(c6_sim::model::Improvement {
                kind: "farm".into(),
                pillaged: false,
            });
        }
    }
    c6_sim::city_economy::assign_citizens(&s.rules, &mut s.game, city);
    let forecast = diplomacy::loyalty_breakdown(&s.rules, &s.game, city);
    assert_eq!(forecast.civilization, 4);
    let expected = 30 * City::LOYALTY_SCALE + forecast.total_units();
    end(&mut s);
    end(&mut s);
    assert_eq!(
        s.game.cities.get(city).unwrap().loyalty_units(),
        expected.clamp(0, City::MAX_LOYALTY_UNITS)
    );
    assert_eq!(
        s.game.systems.religion.population[&city],
        s.game.cities.get(city).unwrap().population
    );
    // A second full round grants the trait loyalty again, without an event.
    s.game.cities.get_mut(city).unwrap().set_loyalty(10);
    let forecast = diplomacy::loyalty_breakdown(&s.rules, &s.game, city);
    assert_eq!(forecast.civilization, 4);
    let expected = 10 * City::LOYALTY_SCALE + forecast.total_units();
    end(&mut s);
    end(&mut s);
    assert_eq!(
        s.game.cities.get(city).unwrap().loyalty_units(),
        expected.clamp(0, City::MAX_LOYALTY_UNITS)
    );
    // Stable loyalty allows a positive food surplus for actual turn growth.
    s.game.cities.get_mut(city).unwrap().set_loyalty(100);
    s.game.cities.get_mut(city).unwrap().food =
        FoodBank::from_hundredths(c6_sim::city_economy::growth_threshold(6));
    assert!(query::city_yields(&s.rules, &s.game, city).food > 1200);
    end(&mut s);
    end(&mut s);
    assert_eq!(s.game.cities.get(city).unwrap().population, 7);
    assert_eq!(
        s.game
            .cities
            .get(city)
            .unwrap()
            .religion_followers
            .values()
            .sum::<u32>(),
        7
    );
    assert_eq!(s.game.systems.religion.population[&city], 7);
    gift(&mut s, city, R);
    assert_eq!(benefits(&s, city), (0, 0));
    gift(&mut s, city, O);
    assert_eq!(benefits(&s, city), (1, 4));
    assert_eq!(s.game.cities.get(city).unwrap().amenities_bonus, 0);
}

#[test]
fn removed_ability_uses_ordinary_conquest_population_loss() {
    let (mut s, city) = fixture();
    remove_trait(Arc::make_mut(&mut s.rules));
    capture(&mut s, O, city);
    let c = s.game.cities.get(city).unwrap();
    assert_eq!(c.population, 5);
    assert_eq!(c.religion_followers.values().sum::<u32>(), 5);
    assert_eq!(s.game.systems.religion.population[&city], 5);
    assert_eq!(benefits(&s, city), (0, 0));
    assert!(!c.occupied);
}

#[test]
fn large_city_capture_loses_a_quarter_and_normalizes_followers() {
    let (mut s, city) = fixture_with_population(17);
    remove_trait(Arc::make_mut(&mut s.rules));

    capture(&mut s, O, city);
    let captured = s.game.cities.get(city).unwrap();
    assert_eq!(captured.population, 13);
    assert_eq!(captured.religion_followers.values().sum::<u32>(), 13);
    assert_eq!(s.game.systems.religion.population[&city], 13);
    assert!(!captured.occupied);

    disposition(&mut s, city, CaptureDisposition::Keep);
    capture(&mut s, R, city);
    assert_eq!(s.game.cities.get(city).unwrap().population, 10);
}

#[test]
fn ordinary_capture_starts_losing_population_at_four() {
    for (before, after) in [(1, 1), (2, 2), (3, 3), (4, 3)] {
        let (mut s, city) = fixture_with_population(before);
        remove_trait(Arc::make_mut(&mut s.rules));
        capture(&mut s, O, city);
        let captured = s.game.cities.get(city).unwrap();
        assert_eq!(
            captured.population, after,
            "population before capture: {before}"
        );
        assert_eq!(captured.worked_plots.len(), after as usize);
    }
}

#[test]
fn great_turkish_bombard_and_peaceful_transfer_preserve_large_city_population() {
    let (mut s, city) = fixture_with_population(17);
    capture(&mut s, O, city);
    assert_eq!(s.game.cities.get(city).unwrap().population, 17);

    let (mut s, city) = fixture_with_population(17);
    remove_trait(Arc::make_mut(&mut s.rules));
    gift(&mut s, city, O);
    assert_eq!(s.game.cities.get(city).unwrap().population, 17);
    assert!(!s.game.cities.get(city).unwrap().occupied);
}
