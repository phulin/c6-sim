//! Combat and lifecycle regressions for fortified sites.
use c6_sim::model::DistrictKind;
#[path = "support/fortified_sites.rs"]
mod support;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use c6_sim::action_space::resolves;
use c6_sim::{
    engine::{AttackMode, AttackTarget, Command, Simulator},
    fortifications::{self as f, FortifiedSiteId as S},
    ids::*,
    model::{Feature, Game, Improvement, PlayerKind, Production, Terrain},
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value, city_policy_modifiers},
    ordinary_content::{CityCondition, PolicyEffect},
    production,
    systems::SystemCommand,
    tactics,
};
use support::*;
fn view(sim: &Simulator, id: S) -> f::FortifiedSite {
    f::site(&sim.rules, &sim.game, id).unwrap()
}

fn free_cities(game: &Game) -> PlayerId {
    game.players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0
}

fn finish_stock_round(s: &mut Simulator) {
    finish_activation(s);
    s.execute(free_cities(&s.game), Command::EndTurn).unwrap();
}

fn siege_city(sim: &Simulator) -> CityId {
    sim.game.board.get(PlotId(150)).unwrap().city.unwrap()
}

fn stock_nuclear_device(game: &mut Game) {
    use c6_sim::{air, environment, setup::GameSpeed};
    let actor = PlayerId(0);
    assert_eq!(
        environment::speed_percent(game),
        GameSpeed::Standard.percent()
    );
    game.players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("uranium".into(), 10);
    air::on_project_completed(game, actor, "manhattan_project");
    air::validate_project(game, actor, "build_nuclear_device").unwrap();
    air::on_project_completed(game, actor, "build_nuclear_device");
}

#[test]
fn enemy_ranged_units_close_only_the_hexes_they_occupy_and_recovery_resumes() {
    let (mut s, _, _, _, _) = fixture();
    let city = siege_city(&s);
    let site = S::City(city);
    let ring = s.game.board.neighbors(view(&s, site).plot);
    assert_eq!(ring.len(), 6);
    for &plot in &ring[..5] {
        unit(&mut s, 0, "archer", plot);
    }
    let friendly = unit(&mut s, 1, "archer", ring[5]);
    assert!(!f::under_siege(&s.rules, &s.game, site));
    s.game.units.get_mut(friendly).unwrap().plot = PlotId(132);
    let civilian = unit(&mut s, 0, "builder", ring[5]);
    assert!(!f::under_siege(&s.rules, &s.game, site));
    s.game.units.get_mut(civilian).unwrap().plot = PlotId(136);

    let last = unit(&mut s, 0, "archer", ring[5]);
    f::set_inner(&mut s.game, site, 179);
    assert!(f::under_siege(&s.rules, &s.game, site));
    activate(&mut s, PlayerId(1));
    finish_stock_round(&mut s);
    assert_eq!(view(&s, site).inner_hp, 179);

    s.game.units.get_mut(last).unwrap().plot = PlotId(120);
    assert!(!f::under_siege(&s.rules, &s.game, site));
    activate(&mut s, PlayerId(1));
    finish_stock_round(&mut s);
    assert_eq!(view(&s, site).inner_hp, 199);
    activate(&mut s, PlayerId(1));
    finish_stock_round(&mut s);
    assert_eq!(view(&s, site).inner_hp, 200);
}

#[test]
fn land_zone_of_control_cannot_close_a_gap_across_a_river() {
    let (mut s, _, _, _, _) = fixture();
    let site = S::City(siege_city(&s));
    let ring = s.game.board.neighbors(view(&s, site).plot);
    unit(&mut s, 0, "warrior", ring[0]);
    unit(&mut s, 0, "warrior", ring[3]);
    assert!(f::under_siege(&s.rules, &s.game, site));

    let edge = (ring[0].min(ring[1]), ring[0].max(ring[1]));
    s.game.board.river_edges.insert(edge);
    assert!(!f::under_siege(&s.rules, &s.game, site));
    unit(&mut s, 0, "archer", ring[1]);
    assert!(f::under_siege(&s.rules, &s.game, site));

    s.game
        .diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .at_war = false;
    assert!(!f::under_siege(&s.rules, &s.game, site));
}

#[test]
fn suppression_can_close_a_siege_gap_but_religious_units_cannot() {
    let (mut s, _, _, _, _) = fixture();
    let site = S::City(siege_city(&s));
    let ring = s.game.board.neighbors(view(&s, site).plot);
    let ranged = unit(&mut s, 0, "archer", ring[0]);
    unit(&mut s, 0, "warrior", ring[3]);
    assert!(!f::under_siege(&s.rules, &s.game, site));

    let religious = unit(&mut s, 0, "apostle", ring[0]);
    s.game.units.get_mut(religious).unwrap().religion = Some(ReligionId(0));
    assert!(!f::under_siege(&s.rules, &s.game, site));

    s.game
        .units
        .get_mut(ranged)
        .unwrap()
        .promotions
        .insert("suppression".into());
    assert!(f::under_siege(&s.rules, &s.game, site));

    s.game.board.set_river(ring[0], ring[1], true);
    assert!(!f::under_siege(&s.rules, &s.game, site));
}

#[test]
fn a_coastal_ring_uses_terrain_domain_and_blocks_impassable_wonders() {
    use c6_sim::{geography, model::Terrain};
    let (mut s, _, _, _, _) = fixture();
    let site = S::City(siege_city(&s));
    let ring = s.game.board.neighbors(view(&s, site).plot);
    for &plot in &ring[3..5] {
        s.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    }
    geography::place_wonder(
        &mut s.game,
        geography::NaturalWonder::Matterhorn,
        [ring[5]].into(),
    )
    .unwrap();
    for &plot in &ring[1..3] {
        s.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    unit(&mut s, 0, "warrior", ring[0]);
    let ship = unit(&mut s, 0, "warrior", ring[2]);
    s.game.units.get_mut(ship).unwrap().embarked = true;
    assert!(!f::under_siege(&s.rules, &s.game, site));
    s.game.units.get_mut(ship).unwrap().kind = "privateer".into();
    s.game.units.get_mut(ship).unwrap().embarked = false;
    assert!(!f::under_siege(&s.rules, &s.game, site));
    let center = view(&s, site).plot;
    unit(&mut s, 1, "warrior", center);
    assert!(f::under_siege(&s.rules, &s.game, site));
    s.game.units.get_mut(ship).unwrap().kind = "galley".into();
    assert!(f::under_siege(&s.rules, &s.game, site));

    // A passable Natural Wonder still needs an occupier or Zone of Control.
    s.game.systems.geography.wonders.clear();
    geography::place_wonder(
        &mut s.game,
        geography::NaturalWonder::FountainOfYouth,
        [ring[5]].into(),
    )
    .unwrap();
    let river = (ring[0].min(ring[5]), ring[0].max(ring[5]));
    s.game.board.river_edges.insert(river);
    assert!(!f::under_siege(&s.rules, &s.game, site));

    s.game.board.get_mut(ring[1]).unwrap().terrain = Terrain::Grassland;
    s.game
        .board
        .river_edges
        .insert((ring[0].min(ring[1]), ring[0].max(ring[1])));
    s.game.board.river_edges.remove(&river);
    assert!(!f::under_siege(&s.rules, &s.game, site));
}

#[test]
fn district_siege_and_defense_logistics_apply_to_each_site_separately() {
    use c6_sim::{diplomacy::GovernorKind, diplomacy::Promotion, model::Governor};
    let (mut s, _, _, _, _) = fixture();
    let city = siege_city(&s);
    let center = S::City(city);
    let district = S::District(district(
        &s.rules,
        &mut s.game,
        city,
        DistrictKind::Encampment.as_str(),
        PlotId(103),
        true,
    ));
    let district_plot = view(&s, district).plot;
    let lookout = unit(&mut s, 1, "warrior", district_plot);
    for plot in s.game.board.neighbors(district_plot) {
        unit(&mut s, 0, "archer", plot);
    }
    f::set_inner(&mut s.game, center, 150);
    f::set_inner(&mut s.game, district, 40);
    assert!(!f::under_siege(&s.rules, &s.game, center));
    assert!(f::under_siege(&s.rules, &s.game, district));
    activate(&mut s, PlayerId(1));
    finish_stock_round(&mut s);
    assert_eq!(view(&s, center).inner_hp, 170);
    assert_eq!(view(&s, district).inner_hp, 40);

    for plot in s.game.board.neighbors(view(&s, center).plot) {
        unit(&mut s, 0, "archer", plot);
    }
    walls(&mut s.game, city, 1);
    f::outer_mut(&mut s.game, center).unwrap().damage = 20;
    assert!(f::under_siege(&s.rules, &s.game, center));
    assert!(f::recovery_gate(&s.rules, &s.game, city).is_ok());

    s.game.units.get_mut(lookout).unwrap().plot = view(&s, center).plot;
    unit(&mut s, 0, "archer", district_plot);
    let governor = GovernorKind::Victor.key();
    s.game.cities.get_mut(city).unwrap().governor = Some(governor.into());
    let established_turn = s.game.turn + 1;
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .governors
        .push(Governor {
            kind: governor.into(),
            city: Some(city),
            established_turn,
            promotions: [Promotion::DefenseLogistics.key().into()].into(),
            ..Default::default()
        });
    assert!(f::under_siege(&s.rules, &s.game, center));
    s.game.turn = established_turn;
    assert!(!f::under_siege(&s.rules, &s.game, center));
    assert!(!f::under_siege(&s.rules, &s.game, district));
    activate(&mut s, PlayerId(1));
    finish_stock_round(&mut s);
    assert_eq!(view(&s, center).inner_hp, 190);
    assert_eq!(view(&s, district).inner_hp, 60);
    assert_eq!(view(&s, center).damage, 20);
}

#[test]
fn stock_siege_skips_impassable_neighbors_and_requires_no_hostile_pressure() {
    let (mut s, _, _, _, _) = fixture();
    let site = S::City(siege_city(&s));
    let ring = s.game.board.neighbors(view(&s, site).plot);
    for &plot in &ring {
        s.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    }
    let gap = s.game.board.get_mut(ring[0]).unwrap();
    gap.terrain = Terrain::Ocean;
    gap.feature = Some(Feature::Ice);
    assert!(f::under_siege(&s.rules, &s.game, site));
    s.game.board.get_mut(ring[0]).unwrap().feature = None;
    assert!(!f::under_siege(&s.rules, &s.game, site));
}

#[test]
fn stock_siege_checks_visible_surface_combat_on_the_site_and_on_neighbors() {
    let (mut s, _, _, _, _) = fixture();
    let site = S::City(siege_city(&s));
    let home = view(&s, site).plot;
    let ring = s.game.board.neighbors(home);
    for &plot in &ring[1..] {
        s.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    }
    let gap = ring[0];
    s.game.board.get_mut(gap).unwrap().terrain = Terrain::Coast;
    unit(&mut s, 0, "builder", home);
    unit(&mut s, 0, "fighter", home);
    assert!(!f::under_siege(&s.rules, &s.game, site));

    // Ranged strength alone qualifies on the surface, including while embarked.
    std::sync::Arc::make_mut(&mut s.rules)
        .units
        .get_mut("archer")
        .unwrap()
        .melee = 0;
    let archer = unit(&mut s, 0, "archer", gap);
    s.game.units.get_mut(archer).unwrap().embarked = true;
    assert!(f::under_siege(&s.rules, &s.game, site));
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .visible
        .remove(&gap);
    assert!(!f::under_siege(&s.rules, &s.game, site));

    s.game.units.get_mut(archer).unwrap().plot = home;
    assert!(f::under_siege(&s.rules, &s.game, site));
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .visible
        .remove(&home);
    assert!(!f::under_siege(&s.rules, &s.game, site));
}

#[test]
fn stock_siege_projects_from_a_visible_unit_or_hostile_defensible_district() {
    let (mut s, own_city, _, _, _) = fixture();
    let site = S::City(siege_city(&s));
    let home = view(&s, site).plot;
    let ring = s.game.board.neighbors(home);
    for &plot in &ring[1..] {
        s.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    }
    let gap = ring[0];
    let source = s
        .game
        .board
        .neighbors(gap)
        .into_iter()
        .find(|&plot| {
            s.game.board.distance(plot, home) == Some(2)
                && s.game.board.get(plot).unwrap().district.is_none()
        })
        .unwrap();
    let warrior = unit(&mut s, 0, "warrior", source);
    assert!(f::under_siege(&s.rules, &s.game, site));

    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .visible
        .remove(&source);
    assert!(!f::under_siege(&s.rules, &s.game, site));
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .visible
        .insert(source);
    s.game.board.set_river(source, gap, true);
    assert!(!f::under_siege(&s.rules, &s.game, site));

    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .visible
        .remove(&source);
    s.game.board.get_mut(gap).unwrap().terrain = Terrain::Coast;
    s.game.units.get_mut(warrior).unwrap().hp = 0;
    let ward = district(
        &s.rules,
        &mut s.game,
        own_city,
        DistrictKind::Encampment.as_str(),
        source,
        true,
    );
    assert!(f::under_siege(&s.rules, &s.game, site));
    s.game.districts.get_mut(ward).unwrap().pillaged = true;
    assert!(!f::under_siege(&s.rules, &s.game, site));
    let ward = s.game.districts.get_mut(ward).unwrap();
    ward.pillaged = false;
    ward.construction = production::ConstructionStatus::Placed;
    assert!(!f::under_siege(&s.rules, &s.game, site));
}

#[test]
fn stock_round_close_recovers_garrisons_after_each_owners_units() {
    let (mut s, _, _, _, _) = fixture();
    let first = S::City(city(&mut s.game, 0, PlotId(103)));
    let second = S::City(siege_city(&s));
    let mut gaps = Vec::new();
    for site in [first, second] {
        let ring = s.game.board.neighbors(view(&s, site).plot);
        for &plot in &ring[1..] {
            s.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
        }
        gaps.push(ring[0]);
        f::apply_layers(&s.rules, &mut s.game, site, 0, 30, false);
    }

    let early_archer = unit(&mut s, 0, "archer", gaps[1]);
    let late_start = s
        .game
        .board
        .neighbors(gaps[0])
        .into_iter()
        .find(|&plot| {
            s.game.board.distance(plot, view(&s, first).plot) == Some(2)
                && s.game.board.get(plot).unwrap().district.is_none()
        })
        .unwrap();
    let late_archer = unit(&mut s, 1, "archer", late_start);
    let turn = s.game.turn;
    for (archer, plot) in [(early_archer, gaps[1]), (late_archer, gaps[0])] {
        s.game.units.get_mut(archer).unwrap().hp = 50;
        s.game.systems.air.fallout.insert(plot, turn + 1);
    }

    activate(&mut s, PlayerId(0));
    assert!(!f::under_siege(&s.rules, &s.game, first));
    finish_activation(&mut s);
    assert_eq!(s.game.turn, turn);
    assert_eq!(view(&s, first).inner_hp, 170);
    assert_eq!(view(&s, second).inner_hp, 170);
    s.execute(
        PlayerId(1),
        Command::MoveTo {
            unit: late_archer,
            destination: gaps[0],
        },
    )
    .unwrap();
    assert_eq!(s.game.units.get(late_archer).unwrap().plot, gaps[0]);
    finish_activation(&mut s);
    assert_eq!(s.game.turn, turn);
    assert_eq!(view(&s, first).inner_hp, 170);
    assert_eq!(view(&s, second).inner_hp, 170);
    s.execute(free_cities(&s.game), Command::EndTurn).unwrap();

    assert_eq!(s.game.turn, turn + 1);
    assert!(!s.game.units.contains(early_archer));
    assert!(!s.game.units.contains(late_archer));
    assert_eq!(view(&s, first).inner_hp, 170);
    assert_eq!(view(&s, second).inner_hp, 190);
    assert_eq!(view(&s, second).last_damage_turn, Some(turn));

    finish_activation(&mut s);
    finish_stock_round(&mut s);
    assert_eq!(view(&s, first).inner_hp, 190);
    assert_eq!(view(&s, second).inner_hp, 200);
}

#[test]
fn authored_garrison_recovery_still_runs_when_the_owner_ends_its_activation() {
    let (mut s, first, _, _, _) = fixture();
    std::sync::Arc::make_mut(&mut s.rules).id = "authored-fortifications".into();
    let site = S::City(first);
    f::set_inner(&mut s.game, site, 170);
    let turn = s.game.turn;

    activate(&mut s, PlayerId(0));
    finish_activation(&mut s);

    assert_eq!(s.game.turn, turn);
    assert_eq!(view(&s, site).inner_hp, 190);
}

#[test]
fn stock_round_close_uses_sight_after_a_fallout_casualty() {
    let (mut s, owner_city, _, _, _) = fixture();
    let owner = PlayerId(0);
    let home = PlotId(103);
    let ward = district(
        &s.rules,
        &mut s.game,
        owner_city,
        DistrictKind::Encampment.as_str(),
        home,
        true,
    );
    let site = S::District(ward);
    let ring = s.game.board.neighbors(home);
    for &plot in &ring[1..] {
        s.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    }
    let gap = ring[0];
    let enemy = unit(&mut s, 1, "archer", gap);
    let lookout_plot = s
        .game
        .board
        .neighbors(gap)
        .into_iter()
        .find(|&plot| {
            s.game.board.distance(plot, home) == Some(2)
                && s.game.board.get(plot).unwrap().district.is_none()
        })
        .unwrap();
    let lookout = unit(&mut s, 0, "scout", lookout_plot);
    s.game.units.get_mut(lookout).unwrap().hp = 50;
    f::set_inner(&mut s.game, site, 75);

    activate(&mut s, owner);
    assert!(c6_sim::visibility::unit_visible(
        &s.rules, &s.game, owner, enemy
    ));
    assert!(f::under_siege(&s.rules, &s.game, site));
    let turn = s.game.turn;
    s.game.systems.air.fallout.insert(lookout_plot, turn + 1);
    finish_activation(&mut s);
    finish_stock_round(&mut s);

    assert_eq!(s.game.turn, turn + 1);
    assert!(!s.game.units.contains(lookout));
    assert!(s.game.units.contains(enemy));
    assert!(!c6_sim::visibility::unit_visible(
        &s.rules, &s.game, owner, enemy
    ));
    assert_eq!(view(&s, site).inner_hp, 95);
}

#[test]
fn stock_round_close_waits_until_world_congress_resolves() {
    use c6_sim::{
        congress::{Agenda, Command as Ballot, Resolution, Session, Side, Target},
        model::Phase,
    };

    let (mut s, city, _, _, _) = fixture();
    let first = PlayerId(0);
    let second = PlayerId(1);
    let site = S::City(city);
    let turn = s.game.turn;
    f::apply_layers(&s.rules, &mut s.game, site, 0, 30, false);
    activate(&mut s, first);
    finish_activation(&mut s);

    s.game.systems.congress.session = Some(Session {
        opened: turn,
        participants: vec![first, second],
        agenda: vec![Agenda {
            resolution: Resolution::UrbanDevelopment,
            ballots: Default::default(),
        }],
    });
    finish_stock_round(&mut s);
    assert!(matches!(s.game.phase, Phase::WorldCongress(_)));
    assert_eq!(s.game.turn, turn);
    assert_eq!(view(&s, site).inner_hp, 170);

    for (actor, expected_hp) in [(first, 170), (second, 190)] {
        s.execute(
            actor,
            Command::System(SystemCommand::Congress(Ballot::Vote {
                agenda: 0,
                side: Side::A,
                target: Target::District(DistrictKind::Campus),
                votes: 1,
            })),
        )
        .unwrap();
        assert_eq!(view(&s, site).inner_hp, expected_hp);
    }
    assert_eq!(s.game.turn, turn + 1);
}

#[test]
fn stock_district_recovery_checks_fallout_and_pillage_but_allows_a_hostile_civilian() {
    let (mut s, _, _, d, _) = fixture();
    let site = S::District(d);
    let plot = view(&s, site).plot;
    unit(&mut s, 0, "builder", plot);
    f::apply_layers(&s.rules, &mut s.game, site, 0, 25, false);
    let turn = s.game.turn;
    s.game.systems.air.fallout.insert(plot, turn + 1);
    f::recover_inner(&s.rules, &mut s.game, site);
    assert_eq!(view(&s, site).inner_hp, 75);

    s.game.systems.air.fallout.clear();
    s.game.districts.get_mut(d).unwrap().pillaged = true;
    f::recover_inner(&s.rules, &mut s.game, site);
    assert_eq!(view(&s, site).inner_hp, 75);

    s.game.districts.get_mut(d).unwrap().pillaged = false;
    f::recover_inner(&s.rules, &mut s.game, site);
    assert_eq!(view(&s, site).inner_hp, 95);
    assert_eq!(view(&s, site).last_damage_turn, Some(turn));
}

#[test]
fn capacity_inventory_steel_injury_and_new_site_profile() {
    let (mut s, _, c, d, _) = fixture();
    assert_eq!(view(&s, S::City(c)).capacity, 0);
    walls(&mut s.game, c, 1);
    s.game.cities.get_mut(c).unwrap().outer_defense.damage = 80;
    assert_eq!(view(&s, S::City(c)).remaining, 20);
    c6_sim::engine::grant_research(&s.rules, &mut s.game, PlayerId(1), "steel", false).unwrap();
    assert_eq!(view(&s, S::City(c)).remaining, 320);
    assert_eq!(view(&s, S::District(d)).remaining, 400);
    let plot = PlotId(56);
    let new = district(
        &s.rules,
        &mut s.game,
        c,
        DistrictKind::Encampment.as_str(),
        plot,
        true,
    );
    assert_eq!(view(&s, S::District(new)).remaining, 320);
    assert!(
        !c6_sim::engine::grant_research(&s.rules, &mut s.game, PlayerId(1), "steel", false)
            .unwrap()
    );
    assert_eq!(view(&s, S::City(c)).remaining, 320);
    assert!(
        s.game
            .districts
            .get(center(&s.game, c))
            .unwrap()
            .buildings
            .is_installed("ancient_walls")
    );
    for (key, yes) in [
        (DistrictKind::Encampment, true),
        (DistrictKind::Ikanda, true),
        (DistrictKind::Thanh, true),
        (DistrictKind::Oppidum, true),
        (DistrictKind::IndustrialZone, false),
    ] {
        assert_eq!(s.rules.districts[key].defensible, yes, "{key}");
    }
}

#[test]
fn city_and_district_strength_use_eligible_owned_units_and_keep_history() {
    let (mut s, _, city, district, _) = fixture();
    let city_defense = |s: &Simulator| tactics::city_defense_strength(&s.rules, &s.game, city);
    let city_ranged = |s: &Simulator| tactics::city_ranged_strength(&s.rules, &s.game, city);
    let owner = PlayerId(1);
    let plot = s.game.cities.get(city).unwrap().plot;
    let guard = unit(&mut s, owner.0, "archer", plot);
    let fighter = unit(&mut s, owner.0, "fighter", plot);
    let robot = unit(&mut s, owner.0, "giant_death_robot", PlotId(151));
    s.game.systems.tactics.strongest_melee.remove(&owner);
    s.game.systems.tactics.strongest_ranged.remove(&owner);
    tactics::on_unit_created(&s.rules, &mut s.game, fighter);
    tactics::on_unit_created(&s.rules, &mut s.game, robot);
    assert!(!s.game.systems.tactics.strongest_melee.contains_key(&owner));
    assert!(!s.game.systems.tactics.strongest_ranged.contains_key(&owner));
    s.game
        .systems
        .tactics
        .units
        .entry(guard)
        .or_default()
        .formation = 2;

    let archer = &s.rules.units["archer"];
    let melee = archer.melee + 10;
    let ranged = archer.ranged + 10;
    assert_eq!(city_defense(&s), melee + 4);
    assert_eq!(city_ranged(&s), 3);
    assert_eq!(f::district_defense(&s.rules, &s.game, district), 1);

    let galley = unit(&mut s, owner.0, "galley", plot);
    s.game.units.get_mut(galley).unwrap().hp = 20;
    assert_eq!(city_defense(&s), s.rules.units["galley"].melee - 8 + 4);
    s.game.units.get_mut(galley).unwrap().plot = PlotId(150);

    s.game.units.get_mut(guard).unwrap().hp = 50;
    assert_eq!(city_defense(&s), melee + 4 - 5);
    s.game.units.get_mut(guard).unwrap().plot = s.game.districts.get(district).unwrap().plot;
    assert_eq!(city_defense(&s), 4);
    assert_eq!(f::district_defense(&s.rules, &s.game, district), melee - 5);

    s.game.units.get_mut(guard).unwrap().embarked = true;
    assert_eq!(f::district_defense(&s.rules, &s.game, district), 1);
    s.game.units.get_mut(guard).unwrap().embarked = false;
    tactics::on_unit_created(&s.rules, &mut s.game, guard);
    s.game.units.remove(guard);
    s.game.systems.tactics.units.remove(&guard);
    s.game
        .players
        .get_mut(owner)
        .unwrap()
        .units
        .retain(|&id| id != guard);
    assert_eq!(city_defense(&s), melee - 10 + 4);
    assert_eq!(city_ranged(&s), ranged);
    assert_eq!(f::district_defense(&s.rules, &s.game, district), melee - 10);
}

#[test]
fn construction_records_formation_and_owner_bonuses_in_each_strength_channel() {
    let (mut sim, _, city, district, _) = fixture();
    let owner = PlayerId(1);
    let player = sim.game.players.get_mut(owner).unwrap();
    player.civilization = "zulu".into();
    player.leader = "shaka".into();
    let district_defense = |sim: &Simulator| f::district_defense(&sim.rules, &sim.game, district);
    let city_ranged = |sim: &Simulator| tactics::city_ranged_strength(&sim.rules, &sim.game, city);

    let warrior = unit(&mut sim, owner.0, "warrior", PlotId(151));
    tactics::grant_formation(
        &sim.rules,
        &mut sim.game,
        warrior,
        tactics::Formation::CorpsOrFleet,
    )
    .unwrap();
    assert_eq!(city_ranged(&sim), 3);

    tactics::on_unit_created(&sim.rules, &mut sim.game, warrior);
    let melee = sim.rules.units["warrior"].melee + 10 + 5;
    assert_eq!(district_defense(&sim), melee - 10);
    assert_eq!(city_ranged(&sim), 3);

    let archer = unit(&mut sim, owner.0, "archer", PlotId(152));
    tactics::grant_formation(
        &sim.rules,
        &mut sim.game,
        archer,
        tactics::Formation::ArmyOrArmada,
    )
    .unwrap();
    tactics::on_unit_created(&sim.rules, &mut sim.game, archer);
    let melee = sim.rules.units["archer"].melee + 17 + 5;
    let ranged = sim.rules.units["archer"].ranged + 17 + 5;
    assert_eq!(district_defense(&sim), melee - 10);
    assert_eq!(city_ranged(&sim), ranged);

    let artillery = unit(&mut sim, owner.0, "rocket_artillery", PlotId(153));
    tactics::on_unit_created(&sim.rules, &mut sim.game, artillery);
    let melee = sim.rules.units["rocket_artillery"].melee;
    assert_eq!(district_defense(&sim), melee - 10);
    assert_eq!(city_ranged(&sim), ranged);
}

#[test]
fn purchased_and_upgraded_unit_strength_outlives_the_unit_and_snapshot() {
    let (mut sim, _, city, _, district) = fixture();
    let owner = PlayerId(1);
    activate(&mut sim, owner);
    let player = sim.game.players.get_mut(owner).unwrap();
    player.technologies.insert("bronze_working".into());
    player.gold.set_cents(100_000);

    sim.execute(
        owner,
        Command::Purchase {
            city,
            item: Production::Unit("spearman".into()),
            currency: c6_sim::engine::Currency::Gold,
        },
    )
    .unwrap();
    let spearman = sim.game.players.get(owner).unwrap().units[0];
    let strength = sim.rules.units["spearman"].melee;
    let district_defense = |sim: &Simulator| f::district_defense(&sim.rules, &sim.game, district);
    assert_eq!(sim.game.systems.tactics.strongest_melee[&owner], strength);
    assert_eq!(district_defense(&sim), strength);
    sim.game.units.get_mut(spearman).unwrap().plot = sim.game.cities.get(city).unwrap().plot;
    assert_eq!(district_defense(&sim), strength - 10);

    tactics::grant_formation(
        &sim.rules,
        &mut sim.game,
        spearman,
        tactics::Formation::CorpsOrFleet,
    )
    .unwrap();
    assert_eq!(sim.game.systems.tactics.strongest_melee[&owner], strength);
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("military_tactics".into());
    finish_stock_round(&mut sim);
    finish_activation(&mut sim);
    assert_eq!(sim.game.active_player, owner);
    let spearman = upgrade_replacement::upgrade(&mut sim, owner, spearman);
    let strength = sim.rules.units["pikeman"].melee + 10;
    assert_eq!(sim.game.systems.tactics.strongest_melee[&owner], strength);

    sim.execute(owner, Command::DisbandUnit { unit: spearman })
        .unwrap();
    assert!(!sim.game.units.contains(spearman));
    let apostle = unit(&mut sim, owner.0, "apostle", PlotId(150));
    tactics::on_unit_created(&sim.rules, &mut sim.game, apostle);
    assert_eq!(sim.game.systems.tactics.strongest_melee[&owner], strength);
    let saved = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    assert_eq!(district_defense(&restored), strength - 10);
}

#[test]
fn free_city_district_uses_its_founders_training_history() {
    let (mut sim, _, city, district, _) = fixture();
    let founder = PlayerId(0);
    let current = PlayerId(1);
    sim.game.cities.get_mut(city).unwrap().founder = founder;
    sim.game.systems.tactics.strongest_melee.insert(founder, 40);
    sim.game.systems.tactics.strongest_melee.insert(current, 25);
    assert_eq!(f::district_defense(&sim.rules, &sim.game, district), 15);
    sim.game.players.get_mut(current).unwrap().kind = c6_sim::model::PlayerKind::FreeCities;
    assert_eq!(f::district_defense(&sim.rules, &sim.game, district), 30);
}

#[test]
fn bastions_and_serialized_legacy_effects_strengthen_both_fortified_sites() {
    let (mut s, _, city, district, _) = fixture();
    assert!(matches!(
        s.rules.policies["bastions"].effects.as_slice(),
        [PolicyEffect::CityModifier(_)]
    ));
    let actor = PlayerId(1);
    walls(&mut s.game, city, 1);
    let archer = unit(&mut s, actor.0, "archer", PlotId(39));
    tactics::on_unit_created(&s.rules, &mut s.game, archer);
    let target = unit(&mut s, 0, "warrior", PlotId(54));
    activate(&mut s, actor);

    let strengths = |s: &Simulator| {
        [
            tactics::city_defense_strength(&s.rules, &s.game, city),
            f::district_defense(&s.rules, &s.game, district),
            tactics::city_ranged_strength(&s.rules, &s.game, city),
        ]
    };
    let [city_defense, district_defense, ranged] = strengths(&s);
    let remaining_hp = |s: &Simulator, command: tactics::Command| {
        let mut battle = Simulator {
            rules: s.rules.clone(),
            game: s.game.clone(),
        };
        battle
            .execute(actor, Command::System(SystemCommand::Tactics(command)))
            .unwrap();
        battle.game.units.get(target).unwrap().hp
    };
    let commands = [
        tactics::Command::CityRangedAttack { city, target },
        tactics::Command::DistrictRangedAttack { district, target },
    ];
    let baseline = commands.clone().map(|command| remaining_hp(&s, command));
    let owner = s.game.players.get_mut(actor).unwrap();
    owner.civics.insert("defensive_tactics".into());
    owner.free_configuration = true;
    s.execute(
        actor,
        Command::SetPolicies {
            policies: vec!["bastions".into()],
        },
    )
    .unwrap();

    let expected = [city_defense + 6, district_defense + 6, ranged + 5];
    assert_eq!(strengths(&s), expected);
    let stock = commands.clone().map(|command| remaining_hp(&s, command));
    assert!(stock.into_iter().zip(baseline).all(|(hp, base)| hp < base));

    std::sync::Arc::make_mut(&mut s.rules)
        .policies
        .get_mut("bastions")
        .unwrap()
        .effects = serde_json::from_str(r#"[{"CityDefense":6},{"CityRanged":5}]"#).unwrap();
    assert_eq!(strengths(&s), expected);
    assert_eq!(commands.map(|command| remaining_hp(&s, command)), stock);
}

#[test]
fn unit_combat_uses_intact_defensive_improvements_and_stored_fortification() {
    let (mut sim, _, _, _, _) = fixture();
    let actor = PlayerId(0);
    let origin = PlotId(120);
    let plot = sim.game.board.neighbors(origin)[0];
    let target = unit(&mut sim, 1, "warrior", plot);
    sim.game.board.get_mut(plot).unwrap().owner = Some(actor);
    sim.game.rng.gameplay.state = 0;

    for (mode, kind, strength) in [
        (AttackMode::Melee, "warrior", 20),
        (AttackMode::Ranged, "archer", 25),
    ] {
        let mut scenario = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        let attacker = unit(&mut scenario, actor.0, kind, origin);
        activate(&mut scenario, actor);
        let command = attack(attacker, AttackTarget::Unit(target), mode);

        for improvement in ["fort", "roman_fort", "great_wall", "pa", "alcazar", "farm"] {
            for (pillaged, turns) in [(false, 0), (false, 1), (true, 2)] {
                let mut trial = Simulator {
                    rules: sim.rules.clone(),
                    game: scenario.game.clone(),
                };
                let tile = trial.game.board.get_mut(plot).unwrap();
                tile.hills = improvement != "farm";
                let terrain_bonus = 3 * i32::from(tile.hills);
                tile.improvement = Some(Improvement {
                    kind: improvement.into(),
                    pillaged,
                });
                trial.game.units.get_mut(target).unwrap().fortified_turns = turns;
                let mut rng = trial.game.rng.clone();
                let roll = 24 + rng.gameplay.below(12).unwrap();
                let bonus = terrain_bonus
                    + 3 * i32::from(turns)
                    + 4 * i32::from(!pillaged && improvement != "farm");
                if mode == AttackMode::Melee {
                    rng.gameplay.below(12);
                }
                trial.execute(actor, command.clone()).unwrap();
                assert_eq!(
                    trial.game.units.get(target).unwrap().hp,
                    100 - tactics::combat_damage(strength - (20 + bonus), roll),
                    "{command:?}, improvement={improvement}, pillaged={pillaged}, turns={turns}"
                );
                assert_eq!(trial.game.rng, rng);
            }
        }
    }
}

#[test]
fn city_and_encampment_strikes_use_target_terrain_and_fortification() {
    let (mut sim, _, city, district, _) = fixture();
    let actor = PlayerId(1);
    let plot = PlotId(54);
    walls(&mut sim.game, city, 1);
    let archer = unit(&mut sim, actor.0, "archer", PlotId(39));
    tactics::on_unit_created(&sim.rules, &mut sim.game, archer);
    sim.game.board.get_mut(PlotId(151)).unwrap().terrain = Terrain::Coast;
    unit(&mut sim, actor.0, "missile_cruiser", PlotId(151));
    let target = unit(&mut sim, 0, "warrior", plot);
    activate(&mut sim, actor);
    sim.game.rng.gameplay.state = 0;

    for command in [
        tactics::Command::CityRangedAttack { city, target },
        tactics::Command::DistrictRangedAttack { district, target },
    ] {
        let mut expected_rng = sim.game.rng.clone();
        let roll = 24 + expected_rng.gameplay.below(12).unwrap();
        assert_eq!(roll, 24);
        for (hills, feature, improvement, fortified_turns, bonus) in [
            (false, None, None, 0, 0),
            (true, None, None, 0, 3),
            (false, Some(Feature::Woods), None, 0, 3),
            (false, Some(Feature::Marsh), None, 0, -2),
            (false, None, None, 1, 3),
            (false, None, None, 2, 6),
            (true, Some(Feature::Woods), None, 2, 12),
            (false, None, Some(("fort", false)), 0, 4),
            (true, None, Some(("alcazar", false)), 2, 13),
            (true, None, Some(("alcazar", true)), 2, 9),
        ] {
            let mut trial = Simulator {
                rules: sim.rules.clone(),
                game: sim.game.clone(),
            };
            let tile = trial.game.board.get_mut(plot).unwrap();
            tile.hills = hills;
            tile.feature = feature;
            tile.improvement = improvement.map(|(kind, pillaged)| Improvement {
                kind: kind.into(),
                pillaged,
            });
            let defender = trial.game.units.get_mut(target).unwrap();
            defender.fortified = fortified_turns > 0;
            defender.fortified_turns = fortified_turns;
            trial
                .execute(
                    actor,
                    Command::System(SystemCommand::Tactics(command.clone())),
                )
                .unwrap();
            assert_eq!(
                trial.game.units.get(target).unwrap().hp,
                100 - tactics::combat_damage(25 - (20 + bonus), roll),
                "{command:?}, hills={hills}, feature={feature:?}, improvement={improvement:?}, fortified_turns={fortified_turns}"
            );
            assert_eq!(trial.game.rng, expected_rng);
        }
    }
}

#[test]
fn conditional_city_strength_uses_the_owning_city_and_keeps_legacy_effect_order() {
    let (mut s, _, city, district, _) = fixture();
    walls(&mut s.game, city, 1);
    let strengths = |s: &Simulator| {
        [
            tactics::city_defense_strength(&s.rules, &s.game, city),
            f::district_defense(&s.rules, &s.game, district),
            tactics::city_ranged_strength(&s.rules, &s.game, city),
        ]
    };
    let [city_defense, district_defense, ranged] = strengths(&s);
    std::sync::Arc::make_mut(&mut s.rules)
        .policies
        .get_mut("bastions")
        .unwrap()
        .effects = vec![
        PolicyEffect::CityDefense(2),
        PolicyEffect::CityModifier(Rule {
            recipient: RecipientKind::City,
            conditions: vec![RecipientCondition::City(CityCondition::PopulationAtLeast(
                5,
            ))],
            operations: vec![
                Operation::Add(Value::CityDefenseStrength(3)),
                Operation::Add(Value::CityRangedStrikeStrength(4)),
            ],
        }),
        PolicyEffect::CityRanged(1),
    ];
    let owner = s.game.players.get_mut(PlayerId(1)).unwrap();
    owner.civics.insert("defensive_tactics".into());
    owner.policies.insert("bastions".into());
    let effect_indices = |s: &Simulator| {
        city_policy_modifiers(&s.rules, &s.game, city)
            .map(|modifier| modifier.effect_index)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        strengths(&s),
        [city_defense + 2, district_defense + 2, ranged + 1]
    );
    assert_eq!(effect_indices(&s), [0, 2]);

    s.game.cities.get_mut(city).unwrap().population = 5;
    assert_eq!(
        strengths(&s),
        [city_defense + 5, district_defense + 5, ranged + 5]
    );
    assert_eq!(effect_indices(&s), [0, 1, 2]);
}

#[test]
fn city_defense_counts_installed_wall_replacements_while_the_shell_remains() {
    let (mut s, _, city, _, _) = fixture();
    let city_defense = |s: &Simulator| tactics::city_defense_strength(&s.rules, &s.game, city);
    let base = city_defense(&s);
    walls(&mut s.game, city, 4);
    assert_eq!(city_defense(&s), base + 9);

    let center = center(&s.game, city);
    let district = s.game.districts.get_mut(center).unwrap();
    district.buildings.set_pillaged("tsikhe", true);
    assert_eq!(city_defense(&s), base + 9);

    s.game.districts.get_mut(center).unwrap().pillaged = true;
    assert!(f::city_remaining(&s.rules, &s.game, city) > 0);
    assert_eq!(city_defense(&s), base + 9);

    std::sync::Arc::make_mut(&mut s.rules)
        .buildings
        .get_mut("tsikhe")
        .unwrap()
        .outer_defense_strength = Some(7);
    assert_eq!(city_defense(&s), base + 13);

    s.game.districts.get_mut(center).unwrap().pillaged = false;
    s.game.cities.get_mut(city).unwrap().outer_defense.damage =
        f::capacity(&s.rules, &s.game, city);
    assert_eq!(city_defense(&s), base);
}

#[test]
fn city_defense_uses_completed_unpillaged_district_strength_values() {
    let (mut sim, _, city, _, _) = fixture();
    let defense = |sim: &Simulator| tactics::city_defense_strength(&sim.rules, &sim.game, city);
    let baseline = defense(&sim);
    for (kind, plot) in [
        (DistrictKind::Preserve, 23),
        (DistrictKind::Bath, 24),
        (DistrictKind::Canal, 25),
        (DistrictKind::Dam, 26),
    ] {
        district(
            &sim.rules,
            &mut sim.game,
            city,
            kind.as_str(),
            PlotId(plot),
            true,
        );
    }
    assert_eq!(defense(&sim), baseline);

    let seowon = district(
        &sim.rules,
        &mut sim.game,
        city,
        DistrictKind::Seowon.as_str(),
        PlotId(37),
        false,
    );
    let neighborhood = district(
        &sim.rules,
        &mut sim.game,
        city,
        DistrictKind::Neighborhood.as_str(),
        PlotId(54),
        true,
    );
    assert_eq!(defense(&sim), baseline + 2);
    sim.game.districts.get_mut(seowon).unwrap().construction =
        production::ConstructionStatus::Complete;
    assert_eq!(defense(&sim), baseline + 4);

    sim.game.districts.get_mut(neighborhood).unwrap().pillaged = true;
    let rules = std::sync::Arc::make_mut(&mut sim.rules);
    rules
        .districts
        .get_mut(DistrictKind::Seowon)
        .unwrap()
        .city_strength_modifier = Some(0);
    rules
        .districts
        .get_mut(DistrictKind::Dam)
        .unwrap()
        .city_strength_modifier = Some(7);
    assert_eq!(defense(&sim), baseline + 7);
}

#[test]
fn bastions_defense_requires_remaining_outer_defenses_and_wall_strength() {
    let (mut sim, _, city, _, _) = fixture();
    let defense = |sim: &Simulator| tactics::city_defense_strength(&sim.rules, &sim.game, city);
    let baseline = defense(&sim);
    let owner = sim.game.players.get_mut(PlayerId(1)).unwrap();
    owner.civics.insert("defensive_tactics".into());
    owner.policies.insert("bastions".into());
    assert_eq!(defense(&sim), baseline);

    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .technologies
        .insert("steel".into());
    assert!(f::city_remaining(&sim.rules, &sim.game, city) > 0);
    assert_eq!(defense(&sim), baseline);

    walls(&mut sim.game, city, 1);
    assert_eq!(defense(&sim), baseline + 9);
    let max = f::capacity(&sim.rules, &sim.game, city);
    f::outer_mut(&mut sim.game, S::City(city)).unwrap().damage = max;
    assert_eq!(defense(&sim), baseline);
}

#[test]
fn city_state_defense_uses_the_largest_living_envoy_total() {
    use c6_sim::model::{Governor, Player, PlayerKind};

    let (mut sim, _, city, _, _) = fixture();
    let city_state = PlayerId(1);
    let first = PlayerId(0);
    sim.game.players.get_mut(city_state).unwrap().kind = PlayerKind::CityState;
    sim.game
        .systems
        .tactics
        .strongest_melee
        .insert(city_state, 30);
    let second = sim.game.players.insert(Player {
        kind: PlayerKind::Major,
        alive: true,
        ..Player::default()
    });
    let defense = |sim: &Simulator| tactics::city_defense_strength(&sim.rules, &sim.game, city);
    let base = defense(&sim);
    let assign = |game: &mut Game, owner, count| {
        game.players
            .get_mut(owner)
            .unwrap()
            .envoys
            .insert(city_state, count);
    };

    assign(&mut sim.game, first, 2);
    assert_eq!(defense(&sim), base + 2);
    assert_eq!(c6_sim::systems::suzerain(&sim.game, city_state), None);

    assign(&mut sim.game, first, 4);
    assign(&mut sim.game, second, 4);
    assert_eq!(defense(&sim), base + 4);
    assert_eq!(c6_sim::systems::suzerain(&sim.game, city_state), None);

    assign(&mut sim.game, second, 9);
    sim.game.players.get_mut(second).unwrap().alive = false;
    assert_eq!(defense(&sim), base + 4);

    let turn = sim.game.turn;
    sim.game
        .players
        .get_mut(first)
        .unwrap()
        .governors
        .push(Governor {
            kind: "amani".into(),
            promotions: ["puppeteer".into()].into(),
            city: Some(city),
            established_turn: turn,
            ..Governor::default()
        });
    assert_eq!(defense(&sim), base + 12);
}

#[test]
fn city_defense_wounds_the_strongest_eligible_garrison_before_comparing_history() {
    let (mut sim, _, _, _, _) = fixture();
    let city = siege_city(&sim);
    let plot = sim.game.cities.get(city).unwrap().plot;
    let owner = PlayerId(1);
    let rules = std::sync::Arc::make_mut(&mut sim.rules);
    rules.units.get_mut("warrior").unwrap().melee = 45;
    rules.units.get_mut("galley").unwrap().melee = 42;
    let garrison = unit(&mut sim, 0, "warrior", plot);
    let unit_state = sim.game.units.get_mut(garrison).unwrap();
    unit_state.hp = 50;
    unit_state.embarked = true;
    unit(&mut sim, owner.0, "galley", plot);
    unit(&mut sim, owner.0, "fighter", plot);
    let defense = |sim: &Simulator| tactics::city_defense_strength(&sim.rules, &sim.game, city);

    assert_eq!(defense(&sim), 40);
    sim.game.units.get_mut(garrison).unwrap().hp = 0;
    assert_eq!(defense(&sim), 42);
    sim.game.systems.tactics.strongest_melee.insert(owner, 53);
    assert_eq!(defense(&sim), 43);
}

#[test]
fn authored_placed_encampment_blocks_entry_and_recovers_ranged_damage() {
    let (mut s, _, c, d, _) = fixture();
    s.game.ruleset_id = "authored-fortifications".into();
    std::sync::Arc::make_mut(&mut s.rules).id = s.game.ruleset_id.clone();
    let plot = s.game.districts.get(d).unwrap().plot;
    s.game.districts.get_mut(d).unwrap().construction = production::ConstructionStatus::Placed;
    let from = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| *p != s.game.cities.get(c).unwrap().plot)
        .unwrap();
    let a = unit(&mut s, 0, "archer", from);
    assert_eq!(view(&s, S::District(d)).capacity, 0);
    assert!(!c6_sim::query::can_enter(&s.rules, &s.game, a, plot));
    let before = s.game.cities.get(c).unwrap().hp;
    s.execute(
        PlayerId(0),
        attack(a, AttackTarget::District(d), AttackMode::Ranged),
    )
    .unwrap();
    assert!(view(&s, S::District(d)).inner_hp < 100);
    assert_eq!(s.game.cities.get(c).unwrap().hp, before);
    assert_eq!(view(&s, S::District(d)).last_damage_turn, Some(s.game.turn));
    let hp = view(&s, S::District(d)).inner_hp;
    f::recover_inner(&s.rules, &mut s.game, S::District(d));
    assert_eq!(view(&s, S::District(d)).inner_hp, (hp + 20).min(100));
}
#[test]
fn district_melee_defeat_occupant_callbacks_entry_and_economic_damage() {
    let (mut s, _, c, d, _) = fixture();
    let plot = s.game.districts.get(d).unwrap().plot;
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("barracks".into());
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .fortification
        .as_mut()
        .unwrap()
        .inner_hp = 1;
    let from = s.game.board.neighbors(plot)[0];
    let a = unit(&mut s, 0, "tank", from);
    let garrison = unit(&mut s, 1, "warrior", plot);
    assert!(
        s.validate(
            PlayerId(0),
            &attack(a, AttackTarget::Unit(garrison), AttackMode::Melee)
        )
        .is_err()
    );
    s.execute(
        PlayerId(0),
        attack(a, AttackTarget::District(d), AttackMode::Melee),
    )
    .unwrap();
    assert_eq!(view(&s, S::District(d)).inner_hp, 0);
    assert_eq!(s.game.units.get(a).unwrap().plot, plot);
    assert!(!s.game.units.contains(garrison));
    assert!(s.game.districts.get(d).unwrap().pillaged);
    assert!(
        s.game
            .districts
            .get(d)
            .unwrap()
            .buildings
            .is_pillaged("barracks")
    );
    assert_eq!(s.game.cities.get(c).unwrap().owner, PlayerId(1));
    assert!(s.game.systems.pending_captures.is_empty());
    f::recover_inner(&s.rules, &mut s.game, S::District(d));
    assert_eq!(view(&s, S::District(d)).inner_hp, 0);
    s.game.units.get_mut(a).unwrap().plot = from;
    f::recover_inner(&s.rules, &mut s.game, S::District(d));
    assert_eq!(view(&s, S::District(d)).inner_hp, 0);
    assert!(s.game.districts.get(d).unwrap().pillaged);
    assert!(c6_sim::query::can_enter(&s.rules, &s.game, a, plot));
}
fn unowned_encampment_approach(s: &Simulator, plot: PlotId) -> PlotId {
    s.game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&neighbor| s.game.board.get(neighbor).unwrap().owner.is_none())
        .unwrap()
}

#[test]
fn stock_move_to_attacks_or_enters_a_depleted_encampment() {
    let actor = PlayerId(0);
    let (mut s, _, _, district, _) = fixture();
    let site = S::District(district);
    let to = view(&s, site).plot;
    let from = unowned_encampment_approach(&s, to);
    let mover = unit(&mut s, actor.0, "tank", from);
    f::set_inner(&mut s.game, site, 0);
    activate(&mut s, actor);
    assert_eq!(view(&s, site).capacity, 0);

    let move_step = Command::MoveUnit { unit: mover, to };
    let move_to = Command::MoveTo {
        unit: mover,
        destination: to,
    };
    let melee = attack(mover, AttackTarget::Plot(to), AttackMode::Melee);
    let original = s.game.clone();
    for (kind, attacks, route, pillaged, civilian) in [
        ("tank", 1, true, true, false),
        ("tank", 0, true, false, false),
        ("tank", 0, true, false, true),
        ("archer", 1, false, false, false),
        ("archer", 0, false, false, false),
        ("builder", 0, false, false, false),
    ] {
        s.game = original.clone();
        let moving = s.game.units.get_mut(mover).unwrap();
        moving.kind = kind.into();
        moving.attacks_remaining = attacks;
        moving.promotions.insert("breakthrough".into());
        if civilian {
            unit(&mut s, 1, "builder", to);
        }
        activate(&mut s, actor);

        let player = s.player_view().unwrap();
        assert!(
            !player.move_unit_destinations(mover).contains(&to),
            "{kind}"
        );
        assert_eq!(
            player.plan_move_to(mover, to),
            route.then(|| vec![to]),
            "{kind} with {attacks} attacks and civilian resident {civilian}"
        );
        assert!(!c6_sim::query::can_enter(&s.rules, &s.game, mover, to));
        assert!(s.validate(actor, &move_step).is_err());
        assert_eq!(s.validate(actor, &melee).is_ok(), pillaged);
        let rng_before = s.game.rng.gameplay.clone();

        s.execute(actor, move_to.clone()).unwrap();
        assert_eq!(
            s.game.units.get(mover).unwrap().plot,
            if route { to } else { from }
        );
        assert_eq!(s.game.districts.get(district).unwrap().pillaged, pillaged);
        assert_eq!(view(&s, site).inner_hp, 0);
        assert_eq!(s.game.rng.gameplay == rng_before, !pillaged);
        if civilian {
            assert!(s.game.units.iter().any(|(_, unit)| {
                unit.owner == actor && unit.kind == "builder" && unit.plot == to
            }));
        }
    }
}

#[test]
fn stock_move_to_cannot_bypass_a_depleted_encampments_enemy_or_movement_checks() {
    let actor = PlayerId(0);
    let (mut s, _, _, district, _) = fixture();
    let site = S::District(district);
    let to = view(&s, site).plot;
    let from = unowned_encampment_approach(&s, to);
    let mover = unit(&mut s, actor.0, "tank", from);
    let moving = s.game.units.get_mut(mover).unwrap();
    moving.attacks_remaining = 0;
    moving.promotions.insert("breakthrough".into());
    f::set_inner(&mut s.game, site, 0);
    activate(&mut s, actor);
    assert!(tactics::moves_after_attacking(&s.game, mover));
    let game = s.game.clone();
    for (resident, controlled, hidden) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        s.game = game.clone();
        if resident {
            unit(&mut s, 1, "warrior", to);
            activate(&mut s, actor);
            assert_eq!(
                s.player_view().unwrap().plan_move_to(mover, to),
                Some(vec![to])
            );
        }
        if controlled {
            s.game
                .systems
                .tactics
                .units
                .entry(mover)
                .or_default()
                .moved_into_zone_of_control = true;
        }
        if hidden {
            s.game.players.get_mut(actor).unwrap().visible.remove(&to);
            assert_eq!(
                s.player_view().unwrap().plan_move_to(mover, to),
                Some(vec![to])
            );
            assert!(
                s.validate(actor, &Command::MoveUnit { unit: mover, to })
                    .is_ok()
            );
        }
        let rng = s.game.rng.gameplay.clone();
        let movement = s.game.units.get(mover).unwrap().movement;
        s.execute(
            actor,
            Command::MoveTo {
                unit: mover,
                destination: to,
            },
        )
        .unwrap();
        let moving = s.game.units.get(mover).unwrap();
        assert_eq!(moving.plot, from);
        assert_eq!(moving.movement, movement);
        assert!(!s.game.districts.get(district).unwrap().pillaged);
        assert_eq!(s.game.rng.gameplay, rng);
    }
}

#[test]
fn stock_move_to_checks_resident_raw_combat_strength_at_a_depleted_encampment() {
    let actor = PlayerId(0);
    let enemy = PlayerId(1);
    for (ranged, bombard) in [(0, 0), (10, 0), (0, 10)] {
        let (mut s, _, _, district, _) = fixture();
        let site = S::District(district);
        let to = view(&s, site).plot;
        let from = unowned_encampment_approach(&s, to);
        let mover = unit(&mut s, actor.0, "tank", from);
        let tank = s.game.units.get_mut(mover).unwrap();
        tank.attacks_remaining = 0;
        tank.promotions.insert("breakthrough".into());
        let builder = std::sync::Arc::make_mut(&mut s.rules)
            .units
            .get_mut("builder")
            .unwrap();
        assert_eq!(builder.melee, 0);
        builder.ranged = ranged;
        builder.bombard = bombard;
        unit(&mut s, enemy.0, "builder", to);
        f::set_inner(&mut s.game, site, 0);
        activate(&mut s, actor);

        let order = Command::MoveTo {
            unit: mover,
            destination: to,
        };
        assert!(s.player_view().unwrap().allows(&order).unwrap());
        s.validate(actor, &order).unwrap();
        s.execute(actor, order).unwrap();

        let blocked = ranged > 0 || bombard > 0;
        assert_eq!(
            s.game.units.get(mover).unwrap().plot,
            if blocked { from } else { to }
        );
        let builder_owner = s.game.units.iter().find_map(|(_, unit)| {
            (unit.kind == "builder" && unit.plot == to).then_some(unit.owner)
        });
        assert_eq!(builder_owner, Some(if blocked { enemy } else { actor }));
    }
}

#[test]
fn stock_ordinary_movement_can_enter_a_nonoperational_encampment() {
    let actor = PlayerId(0);
    for placed in [true, false] {
        let (mut s, _, _, district, _) = fixture();
        let site = S::District(district);
        let to = view(&s, site).plot;
        let from = unowned_encampment_approach(&s, to);
        let mover = unit(&mut s, actor.0, "archer", from);
        let fort = s.game.districts.get_mut(district).unwrap();
        if placed {
            fort.construction = production::ConstructionStatus::Placed;
        } else {
            fort.pillaged = true;
        }
        activate(&mut s, actor);
        assert_eq!(view(&s, site).inner_hp, 100);
        let player = s.player_view().unwrap();
        assert!(player.move_unit_destinations(mover).contains(&to));
        assert_eq!(player.plan_move_to(mover, to), Some(vec![to]));
        assert!(c6_sim::query::can_enter(&s.rules, &s.game, mover, to));
        s.execute(actor, Command::MoveUnit { unit: mover, to })
            .unwrap();
        assert_eq!(s.game.units.get(mover).unwrap().plot, to);
        assert_eq!(view(&s, site).inner_hp, 100);
        assert_eq!(s.game.districts.get(district).unwrap().pillaged, !placed);
    }
}

#[test]
fn stock_melee_targets_the_resident_of_a_placed_encampment() {
    let (mut s, _, _, district, _) = fixture();
    let actor = PlayerId(0);
    let placed = s.game.districts.get_mut(district).unwrap();
    placed.construction = production::ConstructionStatus::Placed;
    let plot = placed.plot;
    let from = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&neighbor| s.game.board.get(neighbor).unwrap().owner.is_none())
        .unwrap();
    let attacker = unit(&mut s, actor.0, "tank", from);
    let plot_target = AttackTarget::Plot(plot);
    let district_target = AttackTarget::District(district);
    let melee = |target| attack(attacker, target, AttackMode::Melee);
    activate(&mut s, actor);
    let site = S::District(district);
    assert_eq!(view(&s, site).inner_hp, 100);

    let before = s.snapshot_json().unwrap();
    for target in [plot_target, district_target] {
        assert!(
            s.player_view()
                .unwrap()
                .attack_availability(attacker, AttackMode::Melee, target)
                .is_none()
        );
        assert!(s.execute(actor, melee(target)).is_err());
    }
    assert_eq!(s.snapshot_json().unwrap(), before);

    let resident = unit(&mut s, 1, "warrior", plot);
    activate(&mut s, actor);
    let player = s.player_view().unwrap();
    for target in [plot_target, AttackTarget::Unit(resident)] {
        assert!(
            player
                .attack_availability(attacker, AttackMode::Melee, target)
                .is_some()
        );
        s.validate(actor, &melee(target)).unwrap();
    }
    assert!(
        player
            .attack_availability(attacker, AttackMode::Melee, district_target)
            .is_none()
    );
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(actor, melee(district_target)).is_err());
    assert_eq!(s.snapshot_json().unwrap(), before);

    s.execute(actor, melee(plot_target)).unwrap();
    assert!(!s.game.units.contains(resident));
    assert_eq!(s.game.units.get(attacker).unwrap().plot, plot);
    assert_eq!(view(&s, site).inner_hp, 100);
    assert_eq!(view(&s, site).last_damage_turn, None);
    let placed = s.game.districts.get(district).unwrap();
    assert_eq!(placed.construction, production::ConstructionStatus::Placed);
    assert!(!placed.pillaged);
}

#[test]
fn damaged_placed_encampment_round_trips_and_can_finish_construction() {
    let (mut s, city, _, _, _) = fixture();
    let owner = PlayerId(0);
    let enemy = PlayerId(1);
    let plot = PlotId(2);
    let from = PlotId(3);
    s.game.board.get_mut(plot).unwrap().owner = Some(owner);
    s.game.cities.get_mut(city).unwrap().territory.insert(plot);
    s.game
        .players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("bronze_working".into());
    s.game
        .players
        .get_mut(enemy)
        .unwrap()
        .gold
        .set_cents(10_000);
    let item = Production::District {
        kind: DistrictKind::Encampment,
        plot,
        layout: Default::default(),
    };
    let next = Production::Unit("scout".into());
    activate(&mut s, owner);
    s.execute(
        owner,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    s.execute(
        owner,
        Command::EditProductionQueue {
            city,
            edit: production::QueueEdit::Append { item: next.clone() },
        },
    )
    .unwrap();
    let district = s.game.board.get(plot).unwrap().district.unwrap();
    let site = S::District(district);
    assert_eq!(view(&s, site).inner_hp, 100);
    let cost = c6_sim::query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
    let invested = cost / 2;
    production::add(&s.rules, &mut s.game, city, invested).unwrap();

    let occupier = unit(&mut s, enemy.0, "tank", plot);
    activate(&mut s, enemy);
    let round = s.game.turn;
    assert!(f::apply_layers(&s.rules, &mut s.game, site, 0, 100, true));

    let saved = s.snapshot_json().unwrap();
    let mut loaded = Simulator::from_snapshot_json(s.rules.clone(), &saved).unwrap();
    assert_eq!(loaded.snapshot_json().unwrap(), saved);
    assert_eq!(view(&loaded, site).inner_hp, 0);
    assert_eq!(view(&loaded, site).last_damage_turn, Some(round));
    let placed = loaded.game.districts.get(district).unwrap();
    assert_eq!(placed.construction, production::ConstructionStatus::Placed);
    assert!(!placed.pillaged);
    assert_eq!(loaded.game.units.get(occupier).unwrap().plot, plot);
    let city_state = loaded.game.cities.get(city).unwrap();
    assert_eq!(city_state.owner, owner);
    assert_eq!(city_state.production.as_ref(), Some(&item));
    assert_eq!(
        city_state.production_bank.queue,
        std::slice::from_ref(&next)
    );
    assert_eq!(city_state.production_bank.invested(&item), invested);

    finish_stock_round(&mut loaded);
    finish_activation(&mut loaded);
    assert_eq!(view(&loaded, site).inner_hp, 0);
    loaded
        .execute(
            enemy,
            Command::MoveUnit {
                unit: occupier,
                to: from,
            },
        )
        .unwrap();
    assert_eq!(loaded.game.units.get(occupier).unwrap().plot, from);
    finish_stock_round(&mut loaded);
    assert_eq!(view(&loaded, site).inner_hp, 20);

    let progress = production::progress(&loaded.game, city);
    production::add(&loaded.rules, &mut loaded.game, city, cost - progress).unwrap();
    finish_activation(&mut loaded);
    finish_stock_round(&mut loaded);
    assert_eq!(view(&loaded, site).inner_hp, 40);
    assert_eq!(view(&loaded, site).last_damage_turn, Some(round));
    assert!(production::district_operational(
        loaded.game.districts.get(district).unwrap()
    ));
    let city_state = loaded.game.cities.get(city).unwrap();
    assert_eq!(city_state.production.as_ref(), Some(&next));
    assert!(city_state.production_bank.queue.is_empty());
    assert!(city_state.production_bank.investment(&item).is_none());
}
#[test]
fn recovery_applies_each_credit_citywide_and_loads_legacy_damage_turn() {
    let (mut s, _, c, d1, d2) = fixture();
    walls(&mut s.game, c, 1);
    s.game.turn = 10;
    for (id, damage) in [
        (S::City(c), 20),
        (S::District(d1), 35),
        (S::District(d2), 4),
    ] {
        let outer = f::outer_mut(&mut s.game, id).unwrap();
        outer.damage = damage;
        outer.last_damage_turn = Some(7);
    }
    s.game.active_player = PlayerId(1);
    s.execute(PlayerId(1), repair(c)).unwrap();
    let rng = s.game.rng.clone();
    production::add(&s.rules, &mut s.game, c, 200).unwrap();
    assert_eq!(view(&s, S::City(c)).damage, 0);
    assert_eq!(view(&s, S::District(d1)).damage, 15);
    assert_eq!(view(&s, S::District(d2)).damage, 0);
    assert_eq!(production::progress(&s.game, c), 0);
    let saved = s.snapshot_json().unwrap();
    let legacy = saved
        .replace(r#""last_damage_turn""#, r#""last_attack_round""#)
        .replace(
            r#""outer_defense":"#,
            r#""outer_repair_remainder":50,"outer_defense":"#,
        );
    let mut replay = Simulator::from_snapshot_json(s.rules.clone(), &legacy).unwrap();
    assert_eq!(view(&replay, S::District(d1)).last_damage_turn, Some(7));
    assert_eq!(replay.snapshot_json().unwrap(), saved);
    for sim in [&mut s, &mut replay] {
        production::add(&sim.rules, &mut sim.game, c, 150).unwrap();
    }
    assert_eq!(s.snapshot_json().unwrap(), replay.snapshot_json().unwrap());
    assert_eq!(s.game.rng, rng);
    assert!(s.game.cities.get(c).unwrap().production.is_none());
    assert_eq!(
        s.game.cities.get(c).unwrap().completed_projects["repair_outer_defenses"],
        1
    );
    assert_eq!(view(&s, S::District(d1)).damage, 0);
    assert_eq!(s.game.cities.get(c).unwrap().production_bank.overflow, 50);
}

#[test]
fn cooldown_counts_only_positive_damage_to_completed_sites() {
    let (mut s, _, c, d, _) = fixture();
    walls(&mut s.game, c, 1);
    s.game.turn = 10;
    s.game.cities.get_mut(c).unwrap().outer_defense.damage = 300;
    let placed = district(
        &s.rules,
        &mut s.game,
        c,
        DistrictKind::Encampment.as_str(),
        PlotId(70),
        false,
    );
    f::apply_layers(&s.rules, &mut s.game, S::District(placed), 0, 1, false);
    assert_eq!(view(&s, S::District(placed)).last_damage_turn, Some(10));
    f::apply_layers(&s.rules, &mut s.game, S::District(d), 0, 0, false);
    assert_eq!(view(&s, S::District(d)).last_damage_turn, None);
    assert!(f::recovery_gate(&s.rules, &s.game, c).is_ok());
    s.game.active_player = PlayerId(1);
    s.execute(PlayerId(1), repair(c)).unwrap();
    production::add(&s.rules, &mut s.game, c, 0).unwrap();
    assert_eq!(view(&s, S::City(c)).damage, 100);

    // Garrison damage reports a positive adjusted change even at the HP floor.
    f::set_inner(&mut s.game, S::District(d), 1);
    f::apply_layers(&s.rules, &mut s.game, S::District(d), 0, 1, false);
    assert_eq!(view(&s, S::District(d)).inner_hp, 1);
    assert_eq!(view(&s, S::District(d)).damage, 0);
    for turn in [10, 11, 12] {
        s.game.turn = turn;
        assert!(f::recovery_gate(&s.rules, &s.game, c).is_err());
    }
    s.game.turn = 13;
    production::add(&s.rules, &mut s.game, c, 100).unwrap();
    assert_eq!(view(&s, S::City(c)).damage, 90);
}
#[test]
fn independent_explicit_city_and_district_shots_use_real_origin() {
    let (mut s, _, c, d1, d2) = fixture();
    walls(&mut s.game, c, 1);
    s.game.active_player = PlayerId(1);
    let plot = s.game.cities.get(c).unwrap().plot;
    let target_plot = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| {
            s.game
                .board
                .distance(*p, s.game.districts.get(d1).unwrap().plot)
                .is_some_and(|d| d <= 2)
                && s.game
                    .board
                    .distance(*p, s.game.districts.get(d2).unwrap().plot)
                    .is_some_and(|d| d <= 2)
                && s.game.board.get(*p).unwrap().district.is_none()
        })
        .unwrap();
    let target = unit(&mut s, 0, "giant_death_robot", target_plot);
    let cmds = [
        (
            S::City(c),
            tactics::Command::CityRangedAttack { city: c, target },
        ),
        (
            S::District(d1),
            tactics::Command::DistrictRangedAttack {
                district: d1,
                target,
            },
        ),
        (
            S::District(d2),
            tactics::Command::DistrictRangedAttack {
                district: d2,
                target,
            },
        ),
    ];
    let actor = PlayerId(1);
    for (site, cmd) in cmds {
        assert!(f::shot_allowed(&s.rules, &s.game, actor, site, target));
        tactics::validate(&s.rules, &s.game, actor, &cmd).unwrap();
        let cmd = Command::System(SystemCommand::Tactics(cmd));
        let hp = s.game.units.get(target).unwrap().hp;
        let before = s.snapshot_json().unwrap();
        s.validate(actor, &cmd).unwrap();
        assert_eq!(s.snapshot_json().unwrap(), before);
        let mut rng = s.game.rng.clone();
        let outcomes = match site {
            S::City(_) => 12,
            S::District(_) => 13,
        };
        rng.gameplay.below(outcomes).unwrap();
        let report = s.execute(actor, cmd.clone()).unwrap();
        assert_eq!(report.events[0], "tactical action completed");
        assert_eq!(s.game.rng, rng);
        assert!(s.game.units.get(target).unwrap().hp < hp);
        assert_eq!(view(&s, site).shots_used, 1);
        assert!(!f::shot_allowed(&s.rules, &s.game, actor, site, target));
        let spent = s.snapshot_json().unwrap();
        assert!(s.validate(actor, &cmd).is_err());
        assert!(s.execute(actor, cmd).is_err());
        assert_eq!(s.snapshot_json().unwrap(), spent);
    }
    assert_eq!(view(&s, S::City(c)).last_damage_turn, None);
    assert_eq!(view(&s, S::District(d1)).last_damage_turn, None);
    tactics::on_player_turn(&s.rules, &mut s.game, actor);
    assert_eq!(view(&s, S::District(d1)).shots_used, 0);
}
#[test]
fn inner_damage_uses_each_sites_pre_attack_outer_defense_integrity() {
    let (mut s, _, city, encampment, _) = fixture();
    walls(&mut s.game, city, 1);
    for site in [S::City(city), S::District(encampment)] {
        let inner_max = view(&s, site).inner_max;
        for (old_wall_damage, wall_percent, raw_inner, expected_wall, expected_inner) in [
            (0, 15, 74, 6, 1),
            (0, 100, 74, 40, 1),
            (50, 50, 25, 20, 13),
            (90, 50, 30, 10, 28),
            (99, 15, 74, 1, 74),
            (100, 15, 74, 0, 74),
        ] {
            f::set_inner(&mut s.game, site, inner_max);
            f::outer_mut(&mut s.game, site).unwrap().damage = old_wall_damage;
            f::damage(
                &s.rules,
                &mut s.game,
                site,
                f::Damage {
                    inner_amount: raw_inner,
                    wall_amount: 40,
                    wall_percent,
                    bypass: false,
                    full_inner: false,
                    melee: false,
                },
            );
            let after = view(&s, site);
            assert_eq!(after.damage, old_wall_damage + expected_wall, "{site:?}");
            assert_eq!(after.inner_hp, inner_max - expected_inner, "{site:?}");
        }
    }

    // The same damage represents a smaller breach after Steel grants Urban Defenses.
    c6_sim::engine::grant_research(&s.rules, &mut s.game, PlayerId(1), "steel", false).unwrap();
    let site = S::District(encampment);
    f::set_inner(&mut s.game, site, 100);
    f::outer_mut(&mut s.game, site).unwrap().damage = 100;
    f::damage(
        &s.rules,
        &mut s.game,
        site,
        f::Damage {
            inner_amount: 72,
            wall_amount: 40,
            wall_percent: 100,
            bypass: false,
            full_inner: false,
            melee: false,
        },
    );
    let after = view(&s, site);
    assert_eq!(after.remaining, 260);
    assert_eq!(after.inner_hp, 82);
}

#[test]
fn city_melee_draws_retaliation_garrison_and_outer_defenses_in_order() {
    for (wall_tier, wall_damage, siege_tower, battering_ram, expected_inner, expected_outer) in [
        (0, 0, false, false, 169, 0),
        (1, 50, false, false, 184, 54),
        (1, 50, true, false, 169, 54),
        (1, 50, true, true, 169, 80),
    ] {
        let (mut sim, _, _, _, _) = fixture();
        let city = siege_city(&sim);
        let site = S::City(city);
        let target = view(&sim, site).plot;
        let origin = sim.game.board.neighbors(target)[0];
        walls(&mut sim.game, city, wall_tier);
        f::outer_mut(&mut sim.game, site).unwrap().damage = wall_damage;
        sim.game
            .systems
            .tactics
            .strongest_melee
            .insert(PlayerId(1), 50);
        let defense = tactics::city_defense_strength(&sim.rules, &sim.game, city);
        std::sync::Arc::make_mut(&mut sim.rules)
            .units
            .get_mut("warrior")
            .unwrap()
            .melee = defense;
        let actor = PlayerId(0);
        let attacker = unit(&mut sim, actor.0, "warrior", origin);
        if siege_tower {
            unit(&mut sim, actor.0, "siege_tower", origin);
        }
        if battering_ram {
            let second_origin = sim.game.board.neighbors(target)[1];
            unit(&mut sim, actor.0, "battering_ram", second_origin);
        }
        sim.game.rng.gameplay.state = 4640;
        let mut rng = sim.game.rng.clone();
        assert_eq!(
            [0; 3].map(|_| 24 + rng.gameplay.below(12).unwrap()),
            [25, 31, 30]
        );

        let command = attack(attacker, AttackTarget::City(city), AttackMode::Melee);
        sim.validate(actor, &command).unwrap();
        sim.execute(actor, command).unwrap();
        assert_eq!(sim.game.units.get(attacker).unwrap().hp, 75);
        assert_eq!(view(&sim, site).inner_hp, expected_inner);
        assert_eq!(view(&sim, site).damage, expected_outer);
        assert_eq!(sim.game.rng, rng);
    }
}

#[test]
fn stock_warrior_melee_matches_recorded_ancient_walls_combat() {
    use c6_sim::{
        MovementPoints,
        capital::CapitalIdentity,
        environment,
        geography::ContinentId,
        setup::{DifficultySettings, GameDifficulty, GameSpeed, StartEra},
    };

    let (mut sim, american_capital, japanese_capital, _, _) = fixture();
    let america = PlayerId(0);
    let japan = PlayerId(1);
    let home = sim.game.cities.get(american_capital).unwrap().plot;
    let american_player = sim.game.players.get_mut(america).unwrap();
    american_player.civilization = "america".into();
    // The recording's legacy Teddy had Roosevelt Corollary, carried by Rough Rider here.
    american_player.leader = "rough_rider_teddy".into();
    american_player.capital = Some(american_capital);
    american_player.capital_identity = Some(CapitalIdentity {
        first_founded_plot: home,
        domination_city: american_capital,
    });
    let japanese_player = sim.game.players.get_mut(japan).unwrap();
    japanese_player.civilization = "japan".into();
    japanese_player.leader = "hojo_tokimune".into();
    japanese_player.capital = Some(japanese_capital);
    sim.game.world.difficulty = Some(DifficultySettings {
        level: GameDifficulty::Prince,
        human_player: america,
    });
    assert_eq!(
        environment::speed_percent(&sim.game),
        GameSpeed::Standard.percent()
    );
    assert_eq!(sim.game.world.start_era, StartEra::Ancient);
    assert_eq!(sim.game.turn, 1);

    let city = siege_city(&sim);
    let site = S::City(city);
    let target = view(&sim, site).plot;
    let neighbors = sim.game.board.neighbors(target);
    let origin = neighbors[0];
    let coast = neighbors[1];
    let nena = ContinentId(0);
    sim.game
        .systems
        .geography
        .continent_names
        .insert(nena, "Nena".into());
    sim.game
        .systems
        .geography
        .continents
        .extend([home, origin, target].map(|plot| (plot, nena)));
    for plot in [origin, target] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Snow;
        tile.hills = true;
    }
    sim.game.board.get_mut(origin).unwrap().resource = Some("copper".into());
    sim.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    walls(&mut sim.game, city, 1);
    sim.game.systems.tactics.strongest_melee.insert(japan, 20);
    let attacker = unit(&mut sim, america.0, "warrior", origin);
    activate(&mut sim, america);

    let before = view(&sim, site);
    assert_eq!((before.inner_hp, before.remaining), (200, 100));
    assert_eq!(
        tactics::city_defense_strength(&sim.rules, &sim.game, city),
        13
    );
    assert_eq!(
        sim.rules.units["warrior"].melee
            + c6_sim::civilization::complete::strength(
                &sim.rules, &sim.game, attacker, None, true, target,
            ),
        25,
    );
    let warrior = sim.game.units.get(attacker).unwrap();
    assert_eq!(
        (
            warrior.hp,
            warrior.movement,
            warrior.attacks_remaining,
            warrior.experience
        ),
        (100, MovementPoints::from_whole(2), 1, 0),
    );

    // Stock Linux Gathering Storm observed these rolls and final synchronous seed.
    sim.game.rng.gameplay.state = 2_245_938_985;
    let mut expected_rng = sim.game.rng.clone();
    assert_eq!(
        [0; 3].map(|_| expected_rng.gameplay.below(12).unwrap()),
        [4, 7, 8],
    );
    assert_eq!(expected_rng.gameplay.state, 3_059_301_340);

    // Reproduce the combat settlement through the checked melee command.
    let command = attack(attacker, AttackTarget::City(city), AttackMode::Melee);
    sim.validate(america, &command).unwrap();
    sim.execute(america, command).unwrap();
    let warrior = sim.game.units.get(attacker).unwrap();
    let after = view(&sim, site);
    assert_eq!((warrior.hp, after.inner_hp, after.remaining), (80, 199, 94));
    assert_eq!(
        (
            warrior.movement,
            warrior.attacks_remaining,
            warrior.experience,
        ),
        (MovementPoints::ZERO, 0, 3),
    );
    assert_eq!((warrior.plot, warrior.owner), (origin, america));
    assert_eq!(after.owner, japan);
    assert_eq!(sim.game.board.get(target).unwrap().owner, Some(japan));
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn city_center_fractional_injury_affects_both_damage_layers_and_melee_retaliation() {
    for (mode, kind) in [
        (AttackMode::Melee, "warrior"),
        (AttackMode::Ranged, "archer"),
    ] {
        for (hp, seed, base_roll, garrison, rolled_incoming, retaliation) in [
            (190, 1977, 35, false, 36, 34),
            (189, 1977, 35, false, 36, 34),
            (191, 1977, 35, false, 35, 34),
            (190, 336, 27, false, 27, 26),
            (190, 1977, 35, true, 35, 35),
        ] {
            let (mut sim, _, _, _, _) = fixture();
            let city = siege_city(&sim);
            let site = S::City(city);
            let plot = view(&sim, site).plot;
            let origin = sim.game.board.neighbors(plot)[0];
            walls(&mut sim.game, city, 1);
            f::outer_mut(&mut sim.game, site).unwrap().damage = 50;
            sim.game.cities.get_mut(city).unwrap().hp = hp;
            sim.game
                .systems
                .tactics
                .strongest_melee
                .insert(PlayerId(1), 50);
            let owner = sim.game.players.get_mut(PlayerId(1)).unwrap();
            owner.civics.insert("nationalism".into());
            owner.policies.insert("national_identity".into());
            if garrison {
                unit(&mut sim, 1, "scout", plot);
            }

            let rules = std::sync::Arc::make_mut(&mut sim.rules);
            rules.units.get_mut("warrior").unwrap().melee = 43;
            rules.units.get_mut("archer").unwrap().ranged = 43 + 17;
            let attacker = unit(&mut sim, 0, kind, origin);
            let (draws, wall_divisor, retaliation) = if mode == AttackMode::Melee {
                unit(&mut sim, 0, "battering_ram", origin);
                (3, 1, retaliation)
            } else {
                (2, 2, 0)
            };
            sim.game.rng.gameplay.state = seed;
            let mut expected_rng = sim.game.rng.clone();
            for _ in 0..draws {
                assert_eq!(24 + expected_rng.gameplay.below(12).unwrap(), base_roll);
            }

            sim.execute(
                PlayerId(0),
                attack(attacker, AttackTarget::City(city), mode),
            )
            .unwrap();
            assert_eq!(sim.game.rng, expected_rng);
            let after = view(&sim, site);
            assert_eq!(
                after.inner_hp,
                hp - (rolled_incoming + 1) / 2,
                "{mode:?} at {hp} HP, garrison={garrison}"
            );
            assert_eq!(
                after.damage,
                50 + rolled_incoming as u32 / wall_divisor,
                "{mode:?} at {hp} HP, garrison={garrison}"
            );
            assert_eq!(
                sim.game.units.get(attacker).unwrap().hp,
                100 - retaliation,
                "{mode:?} at {hp} HP, garrison={garrison}"
            );
        }
    }
}

#[test]
fn city_center_damage_quantizes_the_signed_exponent_to_fixed_point() {
    let (mut sim, _, _, _, _) = fixture();
    let city = siege_city(&sim);
    let site = S::City(city);
    let origin = sim.game.board.neighbors(view(&sim, site).plot)[0];
    sim.game.cities.get_mut(city).unwrap().hp = 190;
    sim.game
        .systems
        .tactics
        .strongest_melee
        .insert(PlayerId(1), 30);
    std::sync::Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("warrior")
        .unwrap()
        .melee = 10;
    let attacker = unit(&mut sim, 0, "warrior", origin);
    sim.game.rng.gameplay.state = 479;
    let mut expected_rng = sim.game.rng.clone();
    assert_eq!(
        [0; 3].map(|_| 24 + expected_rng.gameplay.below(12).unwrap()),
        [24, 24, 24]
    );

    sim.execute(
        PlayerId(0),
        attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    // The exact 19.53125 defense floors the outgoing exponent to -0.375.
    assert_eq!(view(&sim, site).inner_hp, 190 - 16);
    assert_eq!(sim.game.units.get(attacker).unwrap().hp, 100 - 35);
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn city_center_actual_melee_defense_includes_terrain_and_river_crossings() {
    use c6_sim::model::Feature;

    for (hills, feature, river, amphibious, incoming, retaliation) in [
        (false, None, false, false, 31, 31),
        (true, None, false, false, 28, 35),
        (false, Some(Feature::Floodplains), false, false, 34, 29),
        (false, None, true, false, 25, 38),
        (true, None, true, false, 23, 42),
        (false, None, true, true, 31, 31),
    ] {
        let (mut sim, _, _, _, _) = fixture();
        let city = siege_city(&sim);
        let site = S::City(city);
        let plot = view(&sim, site).plot;
        let origin = sim.game.board.neighbors(plot)[0];
        sim.game
            .systems
            .tactics
            .strongest_melee
            .insert(PlayerId(1), 50);
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.hills = hills;
        tile.feature = feature;
        sim.game.board.set_river(origin, plot, river);
        std::sync::Arc::make_mut(&mut sim.rules)
            .units
            .get_mut("warrior")
            .unwrap()
            .melee = 40;
        let attacker = unit(&mut sim, 0, "warrior", origin);
        if amphibious {
            sim.game
                .units
                .get_mut(attacker)
                .unwrap()
                .promotions
                .insert("amphibious".into());
        }
        sim.game.rng.gameplay.state = 781;
        assert_eq!(
            tactics::city_defense_strength(&sim.rules, &sim.game, city),
            40
        );

        sim.execute(
            PlayerId(0),
            attack(attacker, AttackTarget::City(city), AttackMode::Melee),
        )
        .unwrap();
        assert_eq!(view(&sim, site).inner_hp, 200 - incoming);
        assert_eq!(sim.game.units.get(attacker).unwrap().hp, 100 - retaliation);
    }
}

#[test]
fn city_outer_defenses_scale_damage_after_the_garrison_cap() {
    let (mut sim, _, _, _, _) = fixture();
    let city = siege_city(&sim);
    let site = S::City(city);
    let target = view(&sim, site).plot;
    let origin = sim.game.board.neighbors(target)[0];
    walls(&mut sim.game, city, 1);
    f::outer_mut(&mut sim.game, site).unwrap().damage = 50;
    let rules = std::sync::Arc::make_mut(&mut sim.rules);
    let defense = tactics::city_defense_strength(rules, &sim.game, city);
    rules.units.get_mut("warrior").unwrap().melee = defense + 50;
    let attacker = unit(&mut sim, 0, "warrior", origin);
    sim.game.rng.gameplay.state = 682;
    let mut expected_rng = sim.game.rng.clone();
    assert_eq!(
        [0; 3].map(|_| 24 + expected_rng.gameplay.below(12).unwrap()),
        [26, 28, 35]
    );

    sim.execute(
        PlayerId(0),
        attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    let after = view(&sim, site);
    // A raw Outer Defenses roll of 247 caps at 200 before the 15% multiplier.
    assert_eq!(after.damage, 80);
    assert_eq!(after.inner_hp, 101);
    assert_eq!(sim.game.units.get(attacker).unwrap().hp, 96);
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn encampment_wall_percent_uses_capped_damage_and_can_round_to_zero() {
    for (kind, mode, difference, prior_wall_damage, inner_damage, wall_damage) in [
        ("warrior", AttackMode::Melee, 40, 50, 72, 15),
        ("archer", AttackMode::Ranged, 40, 25, 36, 50),
        ("archer", AttackMode::Ranged, -80, 50, 1, 0),
    ] {
        let (mut sim, _, city, encampment, _) = fixture();
        let site = S::District(encampment);
        let target = view(&sim, site).plot;
        let origin = sim
            .game
            .board
            .neighbors(target)
            .into_iter()
            .find(|p| sim.game.board.get(*p).unwrap().district.is_none())
            .unwrap();
        walls(&mut sim.game, city, 1);
        f::outer_mut(&mut sim.game, site).unwrap().damage = prior_wall_damage;
        sim.game
            .systems
            .tactics
            .strongest_melee
            .insert(PlayerId(1), 110);
        let rules = std::sync::Arc::make_mut(&mut sim.rules);
        let defense = f::district_defense(rules, &sim.game, encampment);
        let definition = rules.units.get_mut(kind).unwrap();
        let draws = if mode == AttackMode::Melee {
            definition.melee = defense + difference;
            3
        } else {
            definition.ranged = defense + difference + 17;
            2
        };

        let attacker = unit(&mut sim, 0, kind, origin);
        sim.game.rng.gameplay.state = 189;
        let mut expected_rng = sim.game.rng.clone();
        for _ in 0..draws {
            assert_eq!(24 + expected_rng.gameplay.below(12).unwrap(), 30);
        }
        sim.execute(
            PlayerId(0),
            attack(attacker, AttackTarget::District(encampment), mode),
        )
        .unwrap();

        let after = view(&sim, site);
        assert_eq!(after.inner_hp, 100 - inner_damage, "{mode:?} {difference}");
        assert_eq!(
            after.damage,
            prior_wall_damage + wall_damage,
            "{mode:?} {difference}"
        );
        assert_eq!(sim.game.rng, expected_rng);
    }
}

#[test]
fn zero_effective_attack_strength_deals_minimum_garrison_damage_after_drawing() {
    let (mut sim, _, _, encampment, _) = fixture();
    let site = S::District(encampment);
    let origin = sim.game.board.neighbors(view(&sim, site).plot)[0];
    // The ordinary ranged penalty against a district is 17.
    std::sync::Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("archer")
        .unwrap()
        .ranged = 17;
    let attacker = unit(&mut sim, 0, "archer", origin);
    let mut expected_rng = sim.game.rng.clone();
    expected_rng.gameplay.below(12).unwrap();

    sim.execute(
        PlayerId(0),
        attack(
            attacker,
            AttackTarget::District(encampment),
            AttackMode::Ranged,
        ),
    )
    .unwrap();

    assert_eq!(view(&sim, site).inner_hp, 99);
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn siege_tower_bypass_spends_only_the_two_melee_combat_draws() {
    let (mut s, _, city, encampment, _) = fixture();
    walls(&mut s.game, city, 1);
    let site = S::District(encampment);
    let plot = view(&s, site).plot;
    let from = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| s.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let actor = PlayerId(0);
    let warrior = unit(&mut s, actor.0, "warrior", from);
    let command = attack(
        warrior,
        AttackTarget::District(encampment),
        AttackMode::Melee,
    );
    let mut no_tower = Simulator {
        rules: s.rules.clone(),
        game: s.game.clone(),
    };
    unit(&mut s, actor.0, "siege_tower", from);

    let mut expected = s.game.rng.clone();
    expected.gameplay.below(12).unwrap();
    expected.gameplay.below(12).unwrap();
    s.execute(actor, command.clone()).unwrap();
    assert_eq!(s.game.rng, expected);
    assert_eq!(view(&s, site).remaining, 100);
    assert!(view(&s, site).inner_hp < 99);

    expected.gameplay.below(12).unwrap();
    no_tower.execute(actor, command).unwrap();
    assert_eq!(no_tower.game.rng, expected);
    assert!(view(&no_tower, site).remaining < 100);
    assert_eq!(view(&no_tower, site).inner_hp, 99);
}

#[test]
fn site_attack_choices_match_execution_and_naval_terrain_gate() {
    for (kind, mode) in [
        ("warrior", AttackMode::Melee),
        ("archer", AttackMode::Ranged),
        ("catapult", AttackMode::Bombard),
        ("quadrireme", AttackMode::Ranged),
    ] {
        let (mut s, _, c, d, _) = fixture();
        walls(&mut s.game, c, 1);
        let plot = s.game.districts.get(d).unwrap().plot;
        let from = s
            .game
            .board
            .neighbors(plot)
            .into_iter()
            .find(|p| s.game.board.get(*p).unwrap().district.is_none())
            .unwrap();
        if kind == "quadrireme" {
            s.game.board.get_mut(from).unwrap().terrain = c6_sim::model::Terrain::Coast;
        }
        let a = unit(&mut s, 0, kind, from);
        c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
        let cmd = attack(a, AttackTarget::District(d), mode);
        assert!(
            s.player_view()
                .unwrap()
                .attack_availability(a, mode, AttackTarget::District(d))
                .is_some_and(|availability| matches!(
                    availability,
                    c6_sim::action_space::Availability::Conditional { .. }
                )),
            "{kind}"
        );
        let mut expected = s.game.rng.clone();
        expected.gameplay.below(12).unwrap();
        expected.gameplay.below(12).unwrap();
        if mode == AttackMode::Melee {
            expected.gameplay.below(12).unwrap();
        }
        s.execute(PlayerId(0), cmd).unwrap();
        assert_eq!(view(&s, S::City(c)).inner_hp, 200);
        assert!(view(&s, S::District(d)).remaining < 100);
        assert_eq!(view(&s, S::District(d)).inner_hp, 99);
        assert_eq!(s.game.rng, expected);
    }
    let (mut s, _, _, d, _) = fixture();
    let plot = s.game.districts.get(d).unwrap().plot;
    let from = s.game.board.neighbors(plot)[0];
    s.game.board.get_mut(from).unwrap().terrain = c6_sim::model::Terrain::Coast;
    let a = unit(&mut s, 0, "galley", from);
    let cmd = attack(a, AttackTarget::District(d), AttackMode::Melee);
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(PlayerId(0), cmd).is_err());
    assert_eq!(s.snapshot_json().unwrap(), before);
}
#[test]
fn air_targets_district_without_bypassing_protected_military() {
    use c6_sim::air::{self, Aircraft, Base, Command as A, Target};
    let (mut s, home, c, d, _) = fixture();
    walls(&mut s.game, c, 1);
    let origin = s.game.cities.get(home).unwrap().plot;
    let target_plot = s.game.districts.get(d).unwrap().plot;
    let a = unit(&mut s, 0, "bomber", origin);
    s.game.systems.air.aircraft.insert(
        a,
        Aircraft {
            base: Base::City(home),
            patrol: None,
        },
    );
    let defender = unit(&mut s, 1, "warrior", target_plot);
    let unitcmd = Command::System(SystemCommand::Air(A::Strike {
        unit: a,
        target: Target::Unit(defender),
    }));
    assert!(s.validate(PlayerId(0), &unitcmd).is_err());
    let cmd = Command::System(SystemCommand::Air(A::Strike {
        unit: a,
        target: Target::Plot(target_plot),
    }));
    let options = s.player_view().unwrap().air_options(a);
    assert!(options.iter().any(|family| family.choices.contains(&cmd)
        && !matches!(
            family.availability,
            c6_sim::action_space::Availability::Unconfirmed { .. }
        )));
    s.execute(PlayerId(0), cmd).unwrap();
    assert_eq!(s.game.units.get(defender).unwrap().hp, 100);
    assert_eq!(view(&s, S::City(c)).remaining, 100);
    assert!(view(&s, S::District(d)).remaining < 100);
    assert_eq!(view(&s, S::District(d)).last_damage_turn, Some(s.game.turn));
    assert!(!air::ranged_target_allowed(&s.rules, &s.game, defender));
}
#[test]
fn nuclear_detonation_exhausts_district_defenses_without_stamping_an_attack() {
    use c6_sim::air::{Command as A, Device, Launcher};
    let (mut s, home, c, d, _) = fixture();
    walls(&mut s.game, c, 1);
    let center_plot = s.game.cities.get(c).unwrap().plot;
    let dp = s.game.districts.get(d).unwrap().plot;
    let blast = s
        .game
        .board
        .neighbors(dp)
        .into_iter()
        .find(|p| {
            s.game
                .board
                .distance(*p, center_plot)
                .is_some_and(|n| n > 1)
        })
        .unwrap();
    let origin = s.game.cities.get(home).unwrap().plot;
    let tile = s.game.board.get_mut(origin).unwrap();
    tile.improvement = Some(c6_sim::model::Improvement {
        kind: "missile_silo".into(),
        pillaged: false,
    });
    stock_nuclear_device(&mut s.game);
    s.execute(
        PlayerId(0),
        Command::System(SystemCommand::Air(A::Launch {
            launcher: Launcher::MissileSilo(origin),
            device: Device::Nuclear,
            plot: blast,
        })),
    )
    .unwrap();
    assert_eq!(view(&s, S::District(d)).remaining, 0);
    assert_eq!(view(&s, S::District(d)).inner_hp, 0);
    assert_eq!(view(&s, S::District(d)).last_damage_turn, None);
    assert_eq!(view(&s, S::City(c)).remaining, 100);
    assert_eq!(view(&s, S::City(c)).last_damage_turn, None);
    assert!(f::recovery_gate(&s.rules, &s.game, c).is_ok());
}
#[test]
fn a_pillaged_city_center_repairs_before_garrison_healing_resumes() {
    use c6_sim::air::{self, Command as A, Device, Launcher};
    use c6_sim::model::Production;
    use c6_sim::{production, query, tactics};
    let (mut s, home, city, _, _) = fixture();
    let origin = s.game.cities.get(home).unwrap().plot;
    let plot = s.game.cities.get(city).unwrap().plot;
    let center = s.game.board.get(plot).unwrap().district.unwrap();
    let model = s.game.board.get_mut(origin).unwrap();
    model.improvement = Some(c6_sim::model::Improvement {
        kind: "missile_silo".into(),
        pillaged: false,
    });
    stock_nuclear_device(&mut s.game);
    s.execute(
        PlayerId(0),
        Command::System(SystemCommand::Air(A::Launch {
            launcher: Launcher::MissileSilo(origin),
            device: Device::Nuclear,
            plot,
        })),
    )
    .unwrap();
    assert!(s.game.districts.get(center).unwrap().pillaged);
    assert_eq!(view(&s, S::City(city)).inner_hp, 0);
    let repair = Production::Repair(tactics::RepairTarget::District(center));
    s.game.active_player = PlayerId(1);
    let select = Command::SetProduction {
        city,
        production: repair.clone(),
    };
    assert!(air::fallout_at(&s.game, plot));
    assert!(s.validate(PlayerId(1), &select).is_err());
    f::recover_inner(&s.rules, &mut s.game, S::City(city));
    assert_eq!(view(&s, S::City(city)).inner_hp, 0);

    s.game.systems.air.fallout.clear();
    let enemy = unit(&mut s, 0, "warrior", plot);
    assert!(s.validate(PlayerId(1), &select).is_err());
    s.game.units.get_mut(enemy).unwrap().plot = origin;
    f::recover_inner(&s.rules, &mut s.game, S::City(city));
    assert_eq!(view(&s, S::City(city)).inner_hp, 0);
    s.execute(PlayerId(1), select).unwrap();
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &repair).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut Vec::new()
    ));
    assert!(!s.game.districts.get(center).unwrap().pillaged);
    assert_eq!(view(&s, S::City(city)).inner_hp, 0);
    f::recover_inner(&s.rules, &mut s.game, S::City(city));
    assert_eq!(view(&s, S::City(city)).inner_hp, 20);
}

#[test]
fn wall_family_requires_a_complete_building_replacement_chain() {
    use c6_sim::{
        civilization::{ContentKind, UniqueContent},
        rules::{BuildingDef, Ruleset},
    };
    let mut rules = Ruleset::default();
    let replacement = |kind, parent: &str| UniqueContent {
        kind,
        replaces: Some(parent.into()),
        constructible: true,
        civilization: None,
        leader: None,
    };
    let base = "medieval_walls";
    let parent = "custom_fortification";
    let child = "custom_wall";
    assert!(!f::wall_family(&rules, base));
    for key in [base, parent, child] {
        rules.buildings.insert(key.into(), BuildingDef::default());
    }
    assert!(f::wall_family(&rules, base));
    assert!(!f::wall_family(&rules, child));

    // A wall name can be an intermediate ancestor in a custom family.
    for (actual, ancestor) in [(child, base), (base, parent)] {
        rules
            .unique_content
            .insert(actual.into(), replacement(ContentKind::Building, ancestor));
    }
    assert!(f::wall_family(&rules, child));
    rules.buildings.remove(parent);
    assert!(!f::wall_family(&rules, child));
    rules
        .buildings
        .insert(parent.into(), BuildingDef::default());

    for kind in [ContentKind::District, ContentKind::Building] {
        rules
            .unique_content
            .insert(parent.into(), replacement(kind, child));
        assert!(!f::wall_family(&rules, child));
        assert!(!f::wall_family(&rules, base));
    }
}

#[test]
fn wall_upgrade_requires_every_site_restored_and_steel_obsoletes_construction() {
    use c6_sim::{player_view::ConstructionMethod, query::can_produce};

    const DAMAGED: &str = "repair all outer defenses before upgrading walls";
    const OBSOLETE: &str = "walls obsolete at Steel";
    let (mut s, other, c, d, _) = fixture();
    let actor = PlayerId(1);
    walls(&mut s.game, c, 1);
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(["masonry".into(), "castles".into()]);
    f::outer_mut(&mut s.game, S::District(d)).unwrap().damage = 1;
    s.game.active_player = actor;
    let item = Production::Building("medieval_walls".into());
    let cmd = Command::SetProduction {
        city: c,
        production: item.clone(),
    };
    let check_walls = |s: &Simulator, denial: Option<&str>| {
        let view = s.player_view().unwrap();
        let assess = |city, item: &Production| {
            view.assess_construction(city, item, ConstructionMethod::Select)
        };
        assert_eq!(
            assess(other, &item).unwrap_err(),
            "city is not owned by this player"
        );
        let spare = siege_city(s);
        let wall_denial = |city, order: &Production| {
            assess(city, order)
                .err()
                .filter(|reason| matches!(reason.as_str(), DAMAGED | OBSOLETE))
        };
        for key in [
            "ancient_walls",
            "medieval_walls",
            "renaissance_walls",
            "tsikhe",
        ] {
            let wall = Production::Building(key.into());
            assert_eq!(wall_denial(c, &wall).as_deref(), denial, "{key}");
            assert_eq!(
                wall_denial(spare, &wall).as_deref(),
                denial.filter(|reason| *reason == OBSOLETE),
                "{key} in the undamaged city"
            );
        }
        if denial != Some(OBSOLETE) {
            assert!(assess(spare, &Production::Building("ancient_walls".into())).is_ok());
        }
        let expected = denial.map_or(Ok(()), |reason| Err(reason.to_owned()));
        assert_eq!(assess(c, &item).map(|_| ()), expected);
        assert_eq!(can_produce(&s.rules, &s.game, c, &item), expected);
    };
    check_walls(&s, Some(DAMAGED));
    assert!(s.validate(actor, &cmd).is_err());
    s.execute(actor, repair(c)).unwrap();
    production::add(&s.rules, &mut s.game, c, 100).unwrap();
    f::apply_layers(&s.rules, &mut s.game, S::District(d), 0, 1, false);
    check_walls(&s, None);
    assert!(s.validate(actor, &cmd).is_ok());
    c6_sim::engine::grant_research(&s.rules, &mut s.game, actor, "steel", false).unwrap();
    f::outer_mut(&mut s.game, S::District(d)).unwrap().damage = 1;
    check_walls(&s, Some(OBSOLETE));
    assert!(s.validate(actor, &cmd).is_err());
}
#[test]
fn real_placed_shell_completion_preserves_inner_injury_and_inherits_outer_injury_once() {
    let (mut s, home, _, _, _) = fixture();
    let actor = PlayerId(0);
    let origin = s.game.cities.get(home).unwrap().plot;
    walls(&mut s.game, home, 1);
    s.game.cities.get_mut(home).unwrap().outer_defense.damage = 40;
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("bronze_working".into());
    let plot = (0..s.game.board.plots.len())
        .map(|n| PlotId(n as u32))
        .find(|p| {
            s.game.board.distance(origin, *p) == Some(2)
                && s.game.board.get(*p).unwrap().district.is_none()
        })
        .unwrap();
    s.game.board.get_mut(plot).unwrap().owner = Some(actor);
    s.game.cities.get_mut(home).unwrap().territory.insert(plot);
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let item = c6_sim::model::Production::District {
        kind: DistrictKind::Encampment,
        plot,
        layout: Default::default(),
    };
    s.execute(
        actor,
        Command::SetProduction {
            city: home,
            production: item.clone(),
        },
    )
    .unwrap();
    let d = s.game.board.get(plot).unwrap().district.unwrap();
    assert_eq!(view(&s, S::District(d)).capacity, 0);
    assert_eq!(view(&s, S::District(d)).inner_hp, 100);
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .fortification
        .as_mut()
        .unwrap()
        .inner_hp = 70;
    let cost = c6_sim::query::production_cost_in_city(&s.rules, &s.game, home, &item).unwrap();
    production::add(&s.rules, &mut s.game, home, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &s.rules,
        &mut s.game,
        home,
        &mut vec![]
    ));
    assert_eq!(view(&s, S::District(d)).remaining, 60);
    assert_eq!(view(&s, S::District(d)).inner_hp, 70);
}
fn finish_activation(s: &mut Simulator) {
    for _ in 0..50 {
        let view = s.player_view().unwrap();
        if view.obligations().is_empty() {
            s.execute(view.player(), Command::EndTurn).unwrap();
            return;
        }
        let c = view
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|c| view.obligations().iter().any(|need| resolves(need, c)))
            .expect("fixture required choice");
        s.execute(view.player(), c).unwrap();
    }
    panic!("fixture choice loop");
}
#[test]
fn active_repair_rechecks_cooldown_and_loses_that_turns_production() {
    let (mut s, _, c, d, _) = fixture();
    let actor = PlayerId(1);
    let next = Production::Unit("scout".into());
    walls(&mut s.game, c, 1);
    activate(&mut s, actor);
    f::outer_mut(&mut s.game, S::City(c)).unwrap().damage = 80;
    s.execute(actor, repair(c)).unwrap();
    s.execute(
        actor,
        Command::EditProductionQueue {
            city: c,
            edit: production::QueueEdit::Append { item: next.clone() },
        },
    )
    .unwrap();
    s.game.cities.get_mut(c).unwrap().production_bank.overflow = 250.into();
    f::apply_layers(&s.rules, &mut s.game, S::District(d), 0, 1, false);
    finish_activation(&mut s);
    while s.game.active_player != actor {
        finish_activation(&mut s);
    }

    let city = s.game.cities.get(c).unwrap();
    assert_eq!(city.outer_defense.damage, 80);
    assert_eq!(city.production.as_ref(), Some(&next));
    assert_eq!(city.production_bank.invested(&next), 0);
    assert_eq!(city.production_bank.overflow, 0);
    assert!(
        !city
            .completed_projects
            .contains_key("repair_outer_defenses")
    );
}

#[test]
fn queued_repair_is_dropped_if_damage_resets_the_cooldown_before_promotion() {
    let (mut s, _, c, d, _) = fixture();
    let actor = PlayerId(1);
    let opening = Production::Unit("scout".into());
    let successor = Production::Unit("warrior".into());
    let repair_item = Production::Project("repair_outer_defenses".into());
    walls(&mut s.game, c, 1);
    activate(&mut s, actor);
    f::outer_mut(&mut s.game, S::City(c)).unwrap().damage = 20;
    s.execute(
        actor,
        Command::SetProduction {
            city: c,
            production: opening,
        },
    )
    .unwrap();
    for item in [repair_item.clone(), successor.clone()] {
        s.execute(
            actor,
            Command::EditProductionQueue {
                city: c,
                edit: production::QueueEdit::Append { item },
            },
        )
        .unwrap();
    }
    f::apply_layers(&s.rules, &mut s.game, S::District(d), 0, 1, false);
    s.execute(
        actor,
        Command::EditProductionQueue {
            city: c,
            edit: production::QueueEdit::RemoveActive,
        },
    )
    .unwrap();

    let city = s.game.cities.get(c).unwrap();
    assert_eq!(city.production.as_ref(), Some(&successor));
    assert!(city.production_bank.queue.is_empty());
    assert!(city.production_bank.investment(&repair_item).is_none());
    assert_eq!(city.outer_defense.damage, 20);
}

#[test]
fn fractional_repair_credit_does_not_follow_the_city_when_switching_orders() {
    let (mut s, _, c, d, _) = fixture();
    walls(&mut s.game, c, 1);
    s.game.active_player = PlayerId(1);
    s.game.cities.get_mut(c).unwrap().outer_defense.damage = 4;
    s.execute(PlayerId(1), repair(c)).unwrap();
    production::add(&s.rules, &mut s.game, c, 5).unwrap();
    s.execute(
        PlayerId(1),
        Command::SetProduction {
            city: c,
            production: c6_sim::model::Production::Unit("scout".into()),
        },
    )
    .unwrap();
    production::add(&s.rules, &mut s.game, c, 123).unwrap();
    s.execute(PlayerId(1), repair(c)).unwrap();
    production::add(&s.rules, &mut s.game, c, 5).unwrap();
    assert_eq!(view(&s, S::City(c)).damage, 4);

    let joined = district(
        &s.rules,
        &mut s.game,
        c,
        DistrictKind::Encampment.as_str(),
        PlotId(70),
        true,
    );
    assert_eq!(view(&s, S::District(joined)).damage, 4);
    production::add(&s.rules, &mut s.game, c, 1000).unwrap();
    let city = s.game.cities.get(c).unwrap();
    assert_eq!(city.production_bank.overflow, 1000);
    assert_eq!(
        city.production_bank
            .invested(&Production::Unit("scout".into())),
        123
    );
    assert_eq!(city.completed_projects["repair_outer_defenses"], 1);
    assert_eq!(view(&s, S::District(d)).damage, 0);
    assert_eq!(view(&s, S::District(joined)).damage, 0);
}
#[test]
fn ownership_role_conversion_adds_and_removes_real_components_without_injury_reset() {
    let (mut s, _, c, d, _) = fixture();
    walls(&mut s.game, c, 1);
    let old_hp = 35;
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .fortification
        .as_mut()
        .unwrap()
        .inner_hp = old_hp;
    f::outer_mut(&mut s.game, S::District(d)).unwrap().damage = 60;
    s.game.players.get_mut(PlayerId(0)).unwrap().civilization = "zulu".into();
    s.game.players.get_mut(PlayerId(0)).unwrap().leader = "shaka".into();
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, c, PlayerId(0)).unwrap();
    assert_eq!(s.game.districts.get(d).unwrap().kind, DistrictKind::Ikanda);
    assert_eq!(view(&s, S::District(d)).inner_hp, old_hp);
    assert_eq!(view(&s, S::District(d)).damage, 60);
    let industrial = district(
        &s.rules,
        &mut s.game,
        c,
        DistrictKind::IndustrialZone.as_str(),
        PlotId(72),
        true,
    );
    assert!(
        s.game
            .districts
            .get(industrial)
            .unwrap()
            .fortification
            .is_none()
    );
    s.game.players.get_mut(PlayerId(1)).unwrap().civilization = "gaul".into();
    s.game.players.get_mut(PlayerId(1)).unwrap().leader = "ambiorix".into();
    s.game.cities.get_mut(c).unwrap().outer_defense.damage = 45;
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, c, PlayerId(1)).unwrap();
    assert_eq!(
        s.game.districts.get(industrial).unwrap().kind,
        DistrictKind::Oppidum
    );
    assert_eq!(view(&s, S::District(industrial)).damage, 45);
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, c, PlayerId(0)).unwrap();
    assert_eq!(
        s.game.districts.get(industrial).unwrap().kind,
        DistrictKind::IndustrialZone
    );
    assert!(
        s.game
            .districts
            .get(industrial)
            .unwrap()
            .fortification
            .is_none()
    );
}
#[test]
fn simultaneous_lethal_district_attack_cannot_finish_or_expose_occupants() {
    let (mut s, _, _, d, _) = fixture();
    let plot = s.game.districts.get(d).unwrap().plot;
    let from = s.game.board.neighbors(plot)[0];
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .fortification
        .as_mut()
        .unwrap()
        .inner_hp = 1;
    s.game
        .systems
        .tactics
        .strongest_melee
        .insert(PlayerId(1), 100);
    let attacker = unit(&mut s, 0, "warrior", from);
    s.game.units.get_mut(attacker).unwrap().hp = 1;
    let guard = unit(&mut s, 1, "warrior", plot);
    let rng = s.game.rng.clone();
    s.execute(
        PlayerId(0),
        attack(attacker, AttackTarget::District(d), AttackMode::Melee),
    )
    .unwrap();
    assert!(!s.game.units.contains(attacker));
    assert_eq!(view(&s, S::District(d)).inner_hp, 1);
    assert!(s.game.units.contains(guard));
    assert!(!s.game.districts.get(d).unwrap().pillaged);
    assert!(f::protects(&s.game, PlayerId(1), plot));
    assert!(f::blocks_entry(&s.game, PlayerId(0), plot));
    let mut expected = rng.gameplay;
    expected.below(12).unwrap();
    expected.below(12).unwrap();
    assert_eq!(s.game.rng.gameplay, expected);
}
#[test]
fn city_center_wins_double_lethal_melee_and_can_be_attacked_again() {
    let (mut s, _, c, _, _) = fixture();
    let plot = s.game.cities.get(c).unwrap().plot;
    let from = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| s.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    s.game.cities.get_mut(c).unwrap().hp = 1;
    s.game
        .systems
        .tactics
        .strongest_melee
        .insert(PlayerId(1), 100);
    let attacker = unit(&mut s, 0, "warrior", from);
    s.game.units.get_mut(attacker).unwrap().hp = 1;
    s.execute(
        PlayerId(0),
        attack(attacker, AttackTarget::City(c), AttackMode::Melee),
    )
    .unwrap();
    assert!(!s.game.units.contains(attacker));
    assert_eq!(s.game.cities.get(c).unwrap().hp, 1);
    assert_eq!(s.game.cities.get(c).unwrap().owner, PlayerId(1));
    assert!(!s.game.systems.pending_captures.contains_key(&c));
    let next = unit(&mut s, 0, "tank", from);
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    assert!(
        s.validate(
            PlayerId(0),
            &attack(next, AttackTarget::City(c), AttackMode::Melee)
        )
        .is_ok()
    );
    assert!(f::protects(&s.game, PlayerId(1), plot));
    let saved = s.snapshot_json().unwrap();
    let mut capture = Simulator::from_snapshot_json(s.rules.clone(), &saved).unwrap();
    capture
        .execute(
            PlayerId(0),
            attack(next, AttackTarget::City(c), AttackMode::Melee),
        )
        .unwrap();
    assert_eq!(capture.game.cities.get(c).unwrap().owner, PlayerId(0));
    assert!(capture.game.systems.pending_captures.contains_key(&c));
    // Round close heals the surviving Garrison by 20 HP.
    s.game.units.get_mut(next).unwrap().plot = PlotId(10);
    s.game.active_player = PlayerId(1);
    finish_stock_round(&mut s);
    assert_eq!(s.game.cities.get(c).unwrap().hp, 21);
    assert!(f::protects(&s.game, PlayerId(1), plot));
}
#[test]
fn intercepted_air_strike_damages_defenses_while_an_intercepted_bomber_device_does_not() {
    use c6_sim::air::{Aircraft, Base, Command as A, Device, Launcher, Target};
    for nuclear in [false, true] {
        let (mut s, home, c, d, _) = fixture();
        walls(&mut s.game, c, 1);
        let origin = s.game.cities.get(home).unwrap().plot;
        let plot = s.game.districts.get(d).unwrap().plot;
        let a = unit(&mut s, 0, "bomber", origin);
        s.game.units.get_mut(a).unwrap().hp = if nuclear { 50 } else { 1 };
        s.game.systems.air.aircraft.insert(
            a,
            Aircraft {
                base: Base::City(home),
                patrol: None,
            },
        );
        unit(&mut s, 1, "mobile_sam", plot);
        let command = if nuclear {
            stock_nuclear_device(&mut s.game);
            A::Launch {
                launcher: Launcher::Bomber(a),
                device: Device::Nuclear,
                plot,
            }
        } else {
            A::Strike {
                unit: a,
                target: Target::District(d),
            }
        };
        let before = view(&s, S::District(d));
        s.execute(PlayerId(0), Command::System(SystemCommand::Air(command)))
            .unwrap();
        let after = view(&s, S::District(d));
        if nuclear {
            assert_eq!(after.inner_hp, before.inner_hp);
            assert_eq!(after.damage, before.damage);
            assert_eq!(after.last_damage_turn, before.last_damage_turn);
        } else {
            assert_eq!(after.inner_hp, before.inner_hp - 1);
            assert!(after.damage > before.damage);
            assert_eq!(after.last_damage_turn, Some(s.game.turn));
        }
        assert_eq!(s.game.systems.air.detonations, 0);
    }
}
#[test]
fn foreign_open_borders_still_blocked_and_generic_district_is_not_combat_target() {
    let (mut s, _, c, d, _) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let plot = s.game.districts.get(d).unwrap().plot;
    let from = unowned_encampment_approach(&s, plot);
    let a = unit(&mut s, actor.0, "warrior", from);
    let relation = s.game.diplomacy.relation_mut(actor, rival);
    relation.at_war = false;
    relation.open_borders = true;
    activate(&mut s, actor);
    let step = Command::MoveUnit { unit: a, to: plot };
    for (hp, placed, pillaged) in [
        (100, false, false),
        (0, false, false),
        (100, true, false),
        (0, false, true),
    ] {
        f::set_inner(&mut s.game, S::District(d), hp);
        let district = s.game.districts.get_mut(d).unwrap();
        district.construction = if placed {
            production::ConstructionStatus::Placed
        } else {
            production::ConstructionStatus::Complete
        };
        district.pillaged = pillaged;
        let player = s.player_view().unwrap();
        assert!(!c6_sim::query::can_enter(&s.rules, &s.game, a, plot));
        assert!(!player.move_unit_destinations(a).contains(&plot));
        assert!(player.plan_move_to(a, plot).is_none());
        assert!(s.validate(actor, &step).is_err());
    }
    f::set_inner(&mut s.game, S::District(d), 100);
    s.game.districts.get_mut(d).unwrap().pillaged = false;
    s.game.systems.tactics.strongest_melee.insert(rival, 10);
    assert!(c6_sim::query::can_enter(&s.rules, &s.game, a, plot));
    let player = s.player_view().unwrap();
    assert!(player.move_unit_destinations(a).contains(&plot));
    assert_eq!(player.plan_move_to(a, plot), Some(vec![plot]));
    s.validate(actor, &step).unwrap();
    assert!(
        s.validate(
            PlayerId(0),
            &attack(a, AttackTarget::District(d), AttackMode::Melee)
        )
        .is_err()
    );
    let generic_plot = s
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|p| s.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let generic = district(
        &s.rules,
        &mut s.game,
        c,
        DistrictKind::IndustrialZone.as_str(),
        generic_plot,
        true,
    );
    s.game
        .diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .at_war = true;
    assert!(
        s.validate(
            PlayerId(0),
            &attack(a, AttackTarget::District(generic), AttackMode::Melee)
        )
        .is_err()
    );
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let player = s.player_view().unwrap();
    let sightings = &player.entity_knowledge().unwrap().districts;
    assert_eq!(sightings.current(d).unwrap().owner, PlayerId(1));
    assert_eq!(sightings.current(generic).unwrap().owner, PlayerId(1));
    assert!(player.owned_district(d).is_none());
    assert!(f::site(&s.rules, &s.game, S::District(d)).is_some());
    assert!(f::site(&s.rules, &s.game, S::District(generic)).is_none());
    assert!(
        player
            .attack_availability(a, AttackMode::Melee, AttackTarget::District(d))
            .is_some()
    );
    assert!(
        player
            .attack_availability(a, AttackMode::Melee, AttackTarget::District(generic))
            .is_none()
    );
}
#[test]
fn recovery_uses_project_modifiers_once_without_limes_building_bonus() {
    let (mut s, _, c, _, _) = fixture();
    walls(&mut s.game, c, 1);
    s.game.active_player = PlayerId(1);
    s.game.cities.get_mut(c).unwrap().outer_defense.damage = 30;
    let mut rules = (*s.rules).clone();
    let mut gov = rules.governments["chiefdom"].clone();
    gov.abilities.project_production_percent = 50;
    gov.requirements = Default::default();
    rules
        .governments
        .insert("repair_test_government".into(), gov);
    s.rules = std::sync::Arc::new(rules);
    s.game.players.get_mut(PlayerId(1)).unwrap().government = "repair_test_government".into();
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .government_history
        .insert("repair_test_government".into(), 1);
    s.execute(PlayerId(1), repair(c)).unwrap();
    assert_eq!(
        c6_sim::query::production_yield(&s.rules, &s.game, c, 100),
        150
    );
    let p = s.game.players.get_mut(PlayerId(1)).unwrap();
    p.civics.insert("defensive_tactics".into());
    p.policies = ["limes".into()].into();
    assert_eq!(
        c6_sim::query::production_yield(&s.rules, &s.game, c, 100),
        150
    );
    let rate = c6_sim::query::production_yield(&s.rules, &s.game, c, 100);
    production::add(&s.rules, &mut s.game, c, rate).unwrap();
    assert_eq!(view(&s, S::City(c)).damage, 15);
}
#[test]
fn actual_found_city_after_steel_has_urban_capacity_without_wall_inventory() {
    let (mut s, _, _, _, _) = fixture();
    c6_sim::engine::grant_research(&s.rules, &mut s.game, PlayerId(0), "steel", false).unwrap();
    let plot = s
        .game
        .board
        .ids()
        .find(|p| {
            s.game.board.get(*p).unwrap().district.is_none()
                && s.game
                    .cities
                    .iter()
                    .all(|(_, c)| s.game.board.distance(*p, c.plot).is_some_and(|n| n >= 4))
        })
        .unwrap();
    let settler = unit(&mut s, 0, "settler", plot);
    s.execute(
        PlayerId(0),
        Command::FoundCity {
            settler,
            name: "Urban".into(),
        },
    )
    .unwrap();
    let city = *s
        .game
        .players
        .get(PlayerId(0))
        .unwrap()
        .cities
        .last()
        .unwrap();
    assert_eq!(view(&s, S::City(city)).remaining, 400);
    assert!(
        !s.game
            .districts
            .get(center(&s.game, city))
            .unwrap()
            .buildings
            .installed()
            .any(|key| f::wall_family(&s.rules, key))
    );
}
#[test]
fn defeated_oppidum_loses_real_production_and_power_until_ordinary_repairs() {
    use c6_sim::{environment, model::Production, query};
    let (mut s, _, c, d, _) = fixture();
    s.game.players.get_mut(PlayerId(1)).unwrap().civilization = "gaul".into();
    s.game.players.get_mut(PlayerId(1)).unwrap().leader = "ambiorix".into();
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .technologies
        .extend(["apprenticeship".into(), "industrialization".into()]);
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .resources
        .insert("coal".into(), 10);
    s.game.districts.get_mut(d).unwrap().kind = DistrictKind::Oppidum;
    for key in ["workshop", "factory", "coal_power_plant"] {
        s.game
            .districts
            .get_mut(d)
            .unwrap()
            .buildings
            .install(key.into());
    }
    let campus = district(
        &s.rules,
        &mut s.game,
        c,
        DistrictKind::Campus.as_str(),
        PlotId(72),
        true,
    );
    s.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .install("research_lab".into());
    // Keep this comparison about infrastructure yields rather than specialist jobs.
    let city = s.game.cities.get_mut(c).unwrap();
    city.workforce = Some(c6_sim::city_economy::Workforce {
        unassigned: city.population,
        ..Default::default()
    });
    let before_power = environment::preview_power(&s.rules, &s.game, PlayerId(1)).0[&c].supplied;
    assert!(before_power > 0);
    let before_production = query::city_yields(&s.rules, &s.game, c).production;
    let plot = s.game.districts.get(d).unwrap().plot;
    let from = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| s.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let a = unit(&mut s, 0, "tank", from);
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .fortification
        .as_mut()
        .unwrap()
        .inner_hp = 1;
    s.execute(
        PlayerId(0),
        attack(a, AttackTarget::District(d), AttackMode::Melee),
    )
    .unwrap();
    assert_eq!(
        environment::preview_power(&s.rules, &s.game, PlayerId(1)).0[&c].supplied,
        0
    );
    assert!(query::city_yields(&s.rules, &s.game, c).production < before_production);
    s.game.units.get_mut(a).unwrap().plot = from;
    f::recover_inner(&s.rules, &mut s.game, S::District(d));
    assert_eq!(view(&s, S::District(d)).inner_hp, 0);
    assert_eq!(
        environment::preview_power(&s.rules, &s.game, PlayerId(1)).0[&c].supplied,
        0
    );
    s.game.active_player = PlayerId(1);
    let rng = s.game.rng.clone();
    for target in [
        tactics::RepairTarget::District(d),
        tactics::RepairTarget::Building {
            district: d,
            building: "workshop".into(),
        },
        tactics::RepairTarget::Building {
            district: d,
            building: "factory".into(),
        },
        tactics::RepairTarget::Building {
            district: d,
            building: "coal_power_plant".into(),
        },
    ] {
        let item = Production::Repair(target);
        s.execute(
            PlayerId(1),
            Command::SetProduction {
                city: c,
                production: item.clone(),
            },
        )
        .unwrap();
        let cost = query::production_cost_in_city(&s.rules, &s.game, c, &item).unwrap();
        production::add(&s.rules, &mut s.game, c, cost).unwrap();
        assert!(c6_sim::engine::complete_city_production(
            &s.rules,
            &mut s.game,
            c,
            &mut vec![]
        ));
    }
    assert_eq!(s.game.rng, rng);
    assert!(environment::preview_power(&s.rules, &s.game, PlayerId(1)).0[&c].supplied > 0);
    assert!(query::city_yields(&s.rules, &s.game, c).production >= before_production);
}

#[test]
fn city_center_ranged_and_bombard_can_reach_zero_before_major_melee_capture() {
    for (kind, mode) in [
        ("archer", AttackMode::Ranged),
        ("catapult", AttackMode::Bombard),
    ] {
        let (mut sim, _, target, _, _) = fixture();
        let actor = PlayerId(0);
        let defender = PlayerId(1);
        let site = S::City(target);
        let approaches = sim.game.board.neighbors(view(&sim, site).plot);
        let bombardier = unit(&mut sim, 0, kind, approaches[0]);
        let warrior = unit(&mut sim, 0, "warrior", approaches[1]);
        f::set_inner(&mut sim.game, site, 1);
        activate(&mut sim, actor);

        sim.execute(actor, attack(bombardier, AttackTarget::City(target), mode))
            .unwrap();
        assert_eq!(view(&sim, site).inner_hp, 0);
        assert_eq!(view(&sim, site).owner, defender);
        assert!(sim.game.systems.pending_captures.is_empty());

        sim.execute(
            actor,
            attack(warrior, AttackTarget::City(target), AttackMode::Melee),
        )
        .unwrap();
        assert_eq!(view(&sim, site).owner, actor);
        assert!(sim.game.systems.pending_captures.contains_key(&target));
    }
}

#[test]
fn nonmajor_attacks_use_the_original_capital_claim_and_break_outer_defenses() {
    use c6_sim::{
        capital::CapitalIdentity,
        engine::transfer_city,
        model::{Player, PlayerKind},
    };

    for (kind, mode, transferred) in [
        ("warrior", AttackMode::Melee, false),
        ("warrior", AttackMode::Melee, true),
        ("archer", AttackMode::Ranged, false),
        ("catapult", AttackMode::Bombard, false),
    ] {
        let (mut sim, _, target, _, _) = fixture();
        let site = S::City(target);
        let state = view(&sim, site);
        let actor = PlayerId(0);
        sim.game.players.get_mut(actor).unwrap().kind = PlayerKind::Barbarian;
        let defender = sim.game.players.get_mut(state.owner).unwrap();
        // This claim moved from the first settlement to the target.
        defender.capital_identity = Some(CapitalIdentity {
            first_founded_plot: PlotId(150),
            domination_city: target,
        });
        defender.capital = Some(target);

        if transferred {
            let occupier = sim.game.players.insert(Player {
                alive: true,
                civilization: "rome".into(),
                leader: "trajan".into(),
                government: "chiefdom".into(),
                ..Default::default()
            });
            transfer_city(&sim.rules, &mut sim.game, target, occupier).unwrap();
        }
        let owner = view(&sim, site).owner;
        let from = sim.game.board.neighbors(state.plot)[0];
        let attacker = unit(&mut sim, actor.0, kind, from);
        walls(&mut sim.game, target, 1);
        f::outer_mut(&mut sim.game, site).unwrap().damage =
            f::capacity(&sim.rules, &sim.game, target) - 1;
        f::set_inner(&mut sim.game, site, 0);

        activate(&mut sim, actor);
        let command = attack(attacker, AttackTarget::City(target), mode);
        assert!(
            sim.player_view().unwrap().allows(&command).unwrap(),
            "{mode:?}, transferred={transferred}"
        );
        sim.execute(actor, command).unwrap();

        assert_eq!(view(&sim, site).inner_hp, 1);
        assert_eq!(view(&sim, site).remaining, 0);
        assert_eq!(view(&sim, site).owner, owner);
        let unit = sim.game.units.get(attacker).unwrap();
        assert_eq!(unit.plot, from);
        assert_eq!(unit.hp < 100, mode == AttackMode::Melee);
        assert!(sim.game.systems.pending_captures.is_empty());
    }
}

#[test]
fn nonmajor_city_defeat_uses_founder_and_saved_owner_protections() {
    use c6_sim::{
        diplomacy::{Alliance, AllianceKind, Occupation},
        model::{Diplomacy, Player},
    };

    let original = PlayerId(0);
    let defender = PlayerId(1);
    let actor = PlayerId(2);
    let previous = PlayerId(3);
    let cases = [
        (actor, Some(previous), None, true),
        (original, Some(actor), None, true),
        (original, None, Some((original, defender, true)), true),
        (original, None, Some((original, defender, false)), false),
        (
            original,
            Some(previous),
            Some((defender, previous, true)),
            true,
        ),
        (
            original,
            Some(defender),
            Some((defender, defender, true)),
            false,
        ),
        (
            original,
            Some(previous),
            Some((original, previous, true)),
            false,
        ),
        (original, None, None, false),
    ];
    for (founder, saved_owner, alliance, protected) in cases {
        for legacy_occupation in [false, true] {
            let (mut sim, _, target, _, _) = fixture();
            sim.game.diplomacy.relation_mut(original, defender).at_war = false;
            assert_eq!(free_cities(&sim.game), actor);
            assert_eq!(
                sim.game.players.insert(Player {
                    alive: true,
                    government: "chiefdom".into(),
                    ..Default::default()
                }),
                previous,
            );
            let site = S::City(target);
            let state = view(&sim, site);
            let from = sim.game.board.neighbors(state.plot)[0];
            let attacker = unit(&mut sim, actor.0, "warrior", from);
            let city = sim.game.cities.get_mut(target).unwrap();
            city.founder = founder;
            city.hp = 1;
            if legacy_occupation {
                if let Some(victim) = saved_owner {
                    city.occupied = true;
                    sim.game.systems.diplomacy.occupations.insert(
                        target,
                        Occupation {
                            occupier: defender,
                            victim,
                            grievances: 0,
                        },
                    );
                }
            } else {
                city.owner_before_occupation = saved_owner;
            }
            if let Some((a, b, active)) = alliance {
                sim.game.systems.diplomacy.alliances.insert(
                    Diplomacy::key(a, b),
                    Alliance {
                        a,
                        b,
                        kind: AllianceKind::Research,
                        experience: 0,
                        until: sim.game.turn + u32::from(active),
                        boost_elapsed: 0,
                    },
                );
            }
            activate(&mut sim, actor);

            let report = sim
                .execute(
                    actor,
                    attack(attacker, AttackTarget::City(target), AttackMode::Melee),
                )
                .unwrap();
            assert_eq!(
                sim.game.cities.contains(target),
                protected,
                "founder={founder:?}, saved owner={saved_owner:?}, legacy={legacy_occupation}, Alliance={alliance:?}"
            );
            if protected {
                assert_eq!(view(&sim, site).inner_hp, 1);
                assert_eq!(view(&sim, site).owner, state.owner);
                assert_eq!(sim.game.units.get(attacker).unwrap().plot, from);
            } else {
                assert!(!sim.game.cities.contains(target));
                assert_eq!(sim.game.units.get(attacker).unwrap().plot, state.plot);
                assert!(
                    report
                        .events
                        .iter()
                        .any(|e| e.contains("destroyed in combat"))
                );
            }
            assert!(sim.game.systems.pending_captures.is_empty());
        }
    }
}

#[test]
fn nonmajor_city_defeat_eliminates_only_sovereign_defenders_and_keeps_naval_units_at_sea() {
    use c6_sim::{
        capital::CapitalIdentity,
        engine::transfer_city,
        model::{Player, PlayerKind, Terrain},
    };

    let add_nonmajor = |sim: &mut Simulator, kind| {
        if kind == PlayerKind::FreeCities {
            return free_cities(&sim.game);
        }
        let mut player = Player {
            alive: true,
            kind,
            ..Default::default()
        };
        if kind == PlayerKind::CityState {
            player.government = "chiefdom".into();
            player.government_history = c6_sim::government::initial_history(&player.government);
            player.last_adopted_government_by_tier =
                c6_sim::government::initial_tier_history(&sim.rules, &player.government);
        }
        let id = sim.game.players.insert(player);
        c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, id);
        id
    };

    for (attacker_kind, defender_kind, unit_kind) in [
        (PlayerKind::CityState, PlayerKind::Major, "warrior"),
        (PlayerKind::FreeCities, PlayerKind::CityState, "warrior"),
        (PlayerKind::CityState, PlayerKind::FreeCities, "galley"),
        (PlayerKind::FreeCities, PlayerKind::Barbarian, "warrior"),
    ] {
        let (mut sim, _, target, _, _) = fixture();
        let major = PlayerId(1);
        let actor = add_nonmajor(&mut sim, attacker_kind);
        let site = S::City(target);
        let plot = view(&sim, site).plot;
        let (defender, original_city) = if defender_kind == PlayerKind::Major {
            // A major retains its original capital claim after losing it.
            let original_city = sim.game.players.get(major).unwrap().cities[1];
            transfer_city(&sim.rules, &mut sim.game, original_city, PlayerId(0)).unwrap();
            (major, original_city)
        } else {
            let defender = add_nonmajor(&mut sim, defender_kind);
            transfer_city(&sim.rules, &mut sim.game, target, defender).unwrap();
            sim.game.cities.get_mut(target).unwrap().founder = defender;
            (defender, target)
        };
        let first_founded_plot = sim.game.cities.get(original_city).unwrap().plot;
        let player = sim.game.players.get_mut(defender).unwrap();
        player.capital = Some(target);
        player.capital_identity = Some(CapitalIdentity {
            first_founded_plot,
            domination_city: original_city,
        });
        sim.game.diplomacy.relation_mut(actor, defender).at_war = true;

        let from = sim
            .game
            .board
            .neighbors(plot)
            .into_iter()
            .find(|p| {
                sim.game.board.get(*p).unwrap().district.is_none()
                    && !sim.game.systems.npc.villages.contains(p)
            })
            .unwrap();
        if unit_kind == "galley" {
            sim.game.board.get_mut(from).unwrap().terrain = Terrain::Coast;
        }
        let attacker = unit(&mut sim, actor.0, unit_kind, from);
        let city_builder =
            (unit_kind == "galley").then(|| unit(&mut sim, defender.0, "builder", plot));
        let settler = unit(&mut sim, defender.0, "settler", PlotId(100));
        let guard = unit(&mut sim, defender.0, "warrior", PlotId(102));
        f::set_inner(&mut sim.game, site, 1);
        activate(&mut sim, actor);

        sim.execute(
            actor,
            attack(attacker, AttackTarget::City(target), AttackMode::Melee),
        )
        .unwrap();
        assert!(!sim.game.cities.contains(target));
        assert!(sim.game.board.get(plot).unwrap().city.is_none());
        assert!(sim.game.systems.pending_captures.is_empty());
        assert_eq!(
            sim.game.units.get(attacker).unwrap().plot,
            if unit_kind == "galley" { from } else { plot }
        );
        if let Some(before_capture) = city_builder {
            assert!(!sim.game.units.contains(before_capture));
            assert!(sim.game.units.iter().any(|(_, unit)| {
                unit.owner == actor && unit.kind == "builder" && unit.plot == plot
            }));
        }
        let survives = matches!(
            defender_kind,
            PlayerKind::Barbarian | PlayerKind::FreeCities
        );
        assert_eq!(sim.game.players.get(defender).unwrap().alive, survives);
        assert_eq!(sim.game.units.contains(settler), survives);
        assert_eq!(sim.game.units.contains(guard), survives);
        assert_eq!(
            sim.game
                .players
                .get(defender)
                .unwrap()
                .capital_identity
                .unwrap()
                .domination_city,
            original_city
        );
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
            .unwrap_or_else(|error| panic!("{attacker_kind:?} vs {defender_kind:?}: {error}"));
    }
}

#[test]
fn nonmajor_city_defeat_removes_the_garrison_only_when_the_attacker_survives() {
    use c6_sim::model::PlayerKind;

    for attacker_hp in [1, 100] {
        let (mut sim, _, target, _, _) = fixture();
        let actor = PlayerId(0);
        let defender = PlayerId(1);
        sim.game.players.get_mut(actor).unwrap().kind = PlayerKind::CityState;
        let site = S::City(target);
        let plot = view(&sim, site).plot;
        let from = sim.game.board.neighbors(plot)[0];
        let attacker = unit(&mut sim, actor.0, "warrior", from);
        sim.game.units.get_mut(attacker).unwrap().hp = attacker_hp;
        let garrison = unit(&mut sim, defender.0, "warrior", plot);
        f::set_inner(&mut sim.game, site, 0);
        activate(&mut sim, actor);

        sim.execute(
            actor,
            attack(attacker, AttackTarget::City(target), AttackMode::Melee),
        )
        .unwrap();

        if attacker_hp == 1 {
            assert!(!sim.game.units.contains(attacker));
            assert_eq!(view(&sim, site).inner_hp, 1);
            assert_eq!(view(&sim, site).owner, defender);
            assert_eq!(sim.game.units.get(garrison).unwrap().plot, plot);
        } else {
            assert!(!sim.game.cities.contains(target));
            assert!(!sim.game.units.contains(garrison));
            assert_eq!(sim.game.units.get(attacker).unwrap().plot, plot);
        }
        assert!(sim.game.systems.pending_captures.is_empty());
    }
}

#[test]
fn stock_major_capture_clears_aircraft_at_defensive_sites_before_lost_base_evacuation() {
    use c6_sim::air::{self, Aircraft, Base};
    use c6_sim::model::Player;

    let (mut sim, _, city, encampment, _) = fixture();
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    let city_plot = view(&sim, S::City(city)).plot;
    let encampment_plot = view(&sim, S::District(encampment)).plot;
    let aerodrome = support::district(
        &sim.rules,
        &mut sim.game,
        city,
        DistrictKind::Aerodrome.as_str(),
        PlotId(40),
        true,
    );
    let from = sim
        .game
        .board
        .neighbors(city_plot)
        .into_iter()
        .find(|p| {
            sim.game.board.get(*p).unwrap().district.is_none()
                && !sim.game.systems.npc.villages.contains(p)
        })
        .unwrap();
    let attacker = unit(&mut sim, actor.0, "tank", from);
    let other_base = siege_city(&sim);
    let other_base_plot = view(&sim, S::City(other_base)).plot;
    let parked = unit(&mut sim, defender.0, "bomber", city_plot);
    let deployed_at_city = unit(&mut sim, defender.0, "fighter", city_plot);
    let deployed_elsewhere = unit(&mut sim, defender.0, "fighter", PlotId(41));
    for (id, base, patrol) in [
        (parked, Base::City(city), None),
        (deployed_at_city, Base::City(other_base), Some(city_plot)),
        (
            deployed_elsewhere,
            Base::Aerodrome(aerodrome),
            Some(PlotId(41)),
        ),
    ] {
        sim.game
            .systems
            .air
            .aircraft
            .insert(id, Aircraft { base, patrol });
    }
    let third_party = sim.game.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        ..Default::default()
    });
    sim.game.diplomacy.relation_mut(actor, third_party).at_war = true;
    sim.game.board.get_mut(encampment_plot).unwrap().terrain = Terrain::Coast;
    let carrier = unit(&mut sim, third_party.0, "aircraft_carrier", encampment_plot);
    let visiting_aircraft = unit(&mut sim, third_party.0, "fighter", encampment_plot);
    let carrier_pairing = Aircraft {
        base: Base::Carrier(carrier),
        patrol: None,
    };
    sim.game
        .systems
        .air
        .aircraft
        .insert(visiting_aircraft, carrier_pairing.clone());
    f::set_inner(&mut sim.game, S::City(city), 1);
    activate(&mut sim, actor);
    air::validate_state(&sim.rules, &sim.game).unwrap();

    sim.execute(
        actor,
        attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();

    assert_eq!(view(&sim, S::City(city)).owner, actor);
    for lost in [parked, deployed_at_city] {
        assert!(!sim.game.units.contains(lost));
        assert!(!sim.game.systems.air.aircraft.contains_key(&lost));
    }
    assert_eq!(
        sim.game.systems.air.aircraft[&deployed_elsewhere],
        Aircraft {
            base: Base::City(other_base),
            patrol: None,
        }
    );
    assert_eq!(
        sim.game.units.get(deployed_elsewhere).unwrap().plot,
        other_base_plot
    );
    assert_eq!(
        sim.game.systems.air.aircraft[&visiting_aircraft],
        carrier_pairing
    );
    assert_eq!(
        sim.game.units.get(visiting_aircraft).unwrap().plot,
        encampment_plot
    );
    air::validate_state(&sim.rules, &sim.game).unwrap();
}
