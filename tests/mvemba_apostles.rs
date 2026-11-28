//! Approximate public-rule Mvemba completion rewards; no native parity claim.
use c6_sim::tactics::PromotionId;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    engine::{self, Command, Simulator},
    hex::Board,
    ids::*,
    model::*,
    production, query, religion,
    rules::Ruleset,
    setup::{self, GameConfig},
};
use std::sync::Arc;

fn fixture(leader: LeaderKind) -> (Simulator, CityId, ReligionId) {
    let rules = Ruleset::stock();
    let mut game = setup::new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            width: 12,
            height: 12,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    game.board = Board::new(
        12,
        12,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        },
    );
    game.units = Default::default();
    game.systems.geography = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
    }
    let actor = PlayerId(0);
    let plot = PlotId(65);
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        population: 8,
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
    let territory: std::collections::BTreeSet<_> = (0..144)
        .map(PlotId)
        .filter(|p| game.board.distance(plot, *p).unwrap() <= 3)
        .collect();
    for id in &territory {
        game.board.get_mut(*id).unwrap().owner = Some(actor);
    }
    game.board.get_mut(plot).unwrap().city = Some(city);
    game.board.get_mut(plot).unwrap().district = Some(center);
    let faith = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Visitor".into(),
        ..Default::default()
    });
    let c = game.cities.get_mut(city).unwrap();
    c.territory = territory;
    c.districts.push(center);
    religion::force_majority(&mut game, city, faith);
    let p = game.players.get_mut(actor).unwrap();
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Kongo));
    p.leader = Some(leader);
    p.cities.push(city);
    p.capital = Some(city);
    p.gold.set_cents(10_000_000);
    p.technologies
        .extend(rules.technologies.keys().filter_map(|key| key.technology()));
    p.civics
        .extend(rules.civics.keys().filter_map(|key| key.civic()));
    p.research = Default::default();
    p.civic_research = Default::default();
    p.visible.extend((0..144).map(PlotId));
    p.discovered.extend((0..144).map(PlotId));
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    configuration_fixture::repair(&mut sim, actor);
    (sim, city, faith)
}
fn item(sim: &Simulator, city: CityId, kind: DistrictKind) -> Production {
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| query::can_place_district(&sim.rules, &sim.game, city, *p, kind).is_ok())
        .unwrap();
    Production::District {
        kind,
        plot,
        layout: Default::default(),
    }
}
fn complete(sim: &mut Simulator, city: CityId, item: Production) -> DistrictId {
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    production::add(&sim.rules, &mut sim.game, city, 1_000_000).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    let Production::District { plot, .. } = item else {
        unreachable!()
    };
    sim.game.board.get(plot).unwrap().district.unwrap()
}
fn apostles(sim: &Simulator) -> Vec<UnitId> {
    sim.game
        .units
        .iter()
        .filter(|(_, u)| u.kind == UnitKind::Apostle)
        .map(|(id, _)| id)
        .collect()
}

#[test]
fn repairs_and_city_ownership_changes_do_not_repeat_rewards() {
    let (mut sim, city, _) = fixture(LeaderKind::MvembaANzinga);
    let target = item(&sim, city, DistrictKind::TheaterSquare);
    let district = complete(&mut sim, city, target);
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: Production::Repair(c6_sim::tactics::RepairTarget::District(district)),
        },
    )
    .unwrap();
    production::add(&sim.rules, &mut sim.game, city, 1_000_000).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    assert!(!sim.game.districts.get(district).unwrap().pillaged);
    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(0)).unwrap();
    religion::on_player_turn(&sim.rules, &mut sim.game, PlayerId(0));
    assert_eq!(apostles(&sim).len(), 1);
}

#[test]
fn faith_is_local_and_sampled_at_completion_instead_of_placement() {
    let (mut sim, city, first) = fixture(LeaderKind::MvembaANzinga);
    let target = item(&sim, city, DistrictKind::TheaterSquare);
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: target,
        },
    )
    .unwrap();
    assert!(apostles(&sim).is_empty());
    let second = sim.game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Completion faith".into(),
        ..Default::default()
    });
    religion::force_majority(&mut sim.game, city, second);
    production::add(&sim.rules, &mut sim.game, city, 1_000_000).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    assert_eq!(
        sim.game.units.get(apostles(&sim)[0]).unwrap().religion,
        Some(second)
    );
    // An empire majority cannot substitute for the completing city's absent majority.
    for plot in [PlotId(0), PlotId(143)] {
        let other = sim.game.cities.insert(City {
            owner: PlayerId(0),
            founder: PlayerId(0),
            plot,
            population: 4,
            religion_followers: [(first, 4)].into(),
            ..Default::default()
        });
        sim.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .cities
            .push(other);
    }
    let state = sim.game.cities.get_mut(city).unwrap();
    state.religious_pressure.clear();
    religion::recompute_followers(state);
    assert_eq!(
        religion::effective_religion(&sim.game, PlayerId(0)),
        Some(first)
    );
    let target = item(&sim, city, DistrictKind::Mbanza);
    complete(&mut sim, city, target);
    assert_eq!(apostles(&sim).len(), 1);
}

#[test]
fn district_gift_uses_shared_charges_and_automatic_martyr_without_spending_faith() {
    let (mut sim, city, faith) = fixture(LeaderKind::MvembaANzinga);
    // Existing acquired worship infrastructure is permitted even though Mvemba cannot build it.
    let district = sim.game.districts.insert(District {
        city,
        plot: PlotId(63),
        kind: DistrictKind::HolySite,
        buildings: [
            BuildingKind::Shrine,
            BuildingKind::Temple,
            BuildingKind::Mosque,
        ]
        .into(),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(PlotId(63)).unwrap().district = Some(district);
    sim.game.world.wonders.insert(WonderKind::HagiaSophia, city);
    sim.game
        .world
        .wonders
        .insert(WonderKind::MontStMichel, city);
    let before = sim
        .game
        .players
        .get(PlayerId(0))
        .unwrap()
        .faith
        .hundredths();
    let target = item(&sim, city, DistrictKind::TheaterSquare);
    complete(&mut sim, city, target);
    let id = apostles(&sim)[0];
    let unit = sim.game.units.get(id).unwrap();
    assert_eq!(unit.religion, Some(faith));
    assert_eq!(unit.charges, 5);
    assert!(unit.promotions.contains_id(PromotionId::Martyr));
    assert!(!religion::promotion_choices(&sim.game, id).contains(&PromotionId::Martyr));
    assert_eq!(religion::promotion_choices(&sim.game, id).len(), 3);
    assert_eq!(
        sim.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .faith
            .hundredths(),
        before
    );
}
