use c6_sim::model::UnitKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::religion::BeliefId;
use c6_sim::{
    Command, Simulator,
    action_space::{ActionFamily, Availability},
    ids::*,
    model::{District, Game, Religion, Terrain, Unit},
    religion::{self, Command as ReligionCommand},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;

struct Fixture {
    sim: Simulator,
    actor: PlayerId,
    city: CityId,
    center: PlotId,
    site: DistrictId,
    religion: ReligionId,
}

fn fixture() -> Fixture {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = game.active_player;
    let p = game.players.get_mut(actor).unwrap();
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
    p.leader = Some(LeaderKind::Trajan);
    let mut sim = Simulator::new(rules, game).unwrap();
    crate::founding::found_first_city(&mut sim, actor);
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let c = sim.game.cities.get(city).unwrap();
    let center = c.plot;
    let plot = *c.territory.iter().find(|&&p| p != center).unwrap();
    let site = sim.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::HolySite,
        buildings: [BuildingKind::Shrine, BuildingKind::Temple].into(),
        ..Default::default()
    });
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.district = Some(site);
    tile.terrain = Terrain::Grassland;
    sim.game.cities.get_mut(city).unwrap().districts.push(site);
    let religion = sim.game.world.religions.insert(Religion {
        founder: actor,
        name: "Local religion".into(),
        beliefs: [BeliefId::WarriorMonks].into(),
        holy_city: Some(city),
    });
    let owner = sim.game.players.get_mut(actor).unwrap();
    owner.religion = Some(religion);
    owner.faith = 100_000.into();
    religion::force_majority(&mut sim.game, city, religion);
    Fixture {
        sim,
        actor,
        city,
        center,
        site,
        religion,
    }
}

fn branch(sim: &Simulator) -> Simulator {
    Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    }
}

fn purchased<'a>(sim: &'a Simulator, kind: UnitKind) -> (UnitId, &'a Unit) {
    sim.game.units.iter().find(|(_, u)| u.kind == kind).unwrap()
}

fn order(city: CityId, kind: UnitKind) -> Command {
    Command::System(SystemCommand::Religion(ReligionCommand::Purchase {
        city,
        kind,
    }))
}

fn offer(sim: &Simulator, actor: PlayerId, city: CityId, kind: UnitKind) -> Option<Availability> {
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    let purchase = ReligionCommand::Purchase { city, kind };
    view.religion_city_options(city)
        .into_iter()
        .find_map(|family| match family.choices {
            ActionFamily::Religion(commands) if commands.contains(&purchase) => {
                Some(family.availability)
            }
            _ => None,
        })
}

fn add_unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: UnitKind) {
    let unit = game.units.insert(Unit {
        owner,
        plot,
        kind,
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(unit);
}

fn assert_rejected(sim: &mut Simulator, actor: PlayerId, command: Command, reason: &str) {
    let before = sim.snapshot_json().unwrap();
    let validation = sim.validate(actor, &command).unwrap_err();
    assert!(format!("{validation:?}").contains(reason), "{validation:?}");
    assert_eq!(sim.execute(actor, command).unwrap_err(), validation);
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn stale_choice_is_rejected_if_the_city_loses_a_purchase_prerequisite() {
    let Fixture {
        mut sim,
        actor,
        city,
        center,
        site,
        religion,
    } = fixture();
    let d = sim.game.districts.get_mut(site).unwrap();
    d.kind = DistrictKind::Lavra;
    d.buildings.remove(BuildingKind::Temple);
    d.buildings.install(BuildingKind::Prasat);
    let command = order(city, UnitKind::Apostle);
    assert_eq!(
        offer(&sim, actor, city, UnitKind::Apostle),
        Some(Availability::Known)
    );
    sim.validate(actor, &command).unwrap();
    let mut rules_without_apostles = (*sim.rules).clone();
    rules_without_apostles.units.remove(UnitKind::Apostle);
    let mut uninstalled = Simulator {
        rules: Arc::new(rules_without_apostles),
        game: sim.game.clone(),
    };
    assert_eq!(offer(&uninstalled, actor, city, UnitKind::Apostle), None);
    assert_rejected(
        &mut uninstalled,
        actor,
        command.clone(),
        "unsupported religious unit",
    );

    sim.game.districts.get_mut(site).unwrap().pillaged = true;
    assert_eq!(
        offer(&sim, actor, city, UnitKind::Apostle),
        Some(Availability::Known)
    );
    let mut pillaged_site = branch(&sim);
    pillaged_site.execute(actor, command.clone()).unwrap();
    assert_eq!(purchased(&pillaged_site, UnitKind::Apostle).1.plot, center);
    let d = sim.game.districts.get_mut(site).unwrap();
    d.pillaged = false;
    d.buildings.set_pillaged(BuildingKind::Prasat, true);
    assert_eq!(offer(&sim, actor, city, UnitKind::Apostle), None);
    assert_eq!(
        offer(&sim, actor, city, UnitKind::Missionary),
        Some(Availability::Known)
    );
    assert_rejected(&mut sim, actor, command.clone(), "intact Temple");
    sim.game
        .districts
        .get_mut(site)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Prasat, false);

    let state = sim.game.cities.get_mut(city).unwrap();
    state.religious_pressure.clear();
    religion::recompute_followers(state);
    assert_eq!(offer(&sim, actor, city, UnitKind::Apostle), None);
    assert_rejected(&mut sim, actor, command.clone(), "majority religion");
    religion::force_majority(&mut sim.game, city, religion);

    let holy_site = sim.game.districts.get(site).unwrap().plot;
    add_unit(&mut sim.game, actor, center, UnitKind::Guru);
    add_unit(&mut sim.game, actor, holy_site, UnitKind::Missionary);
    assert_eq!(
        offer(&sim, actor, city, UnitKind::Apostle),
        Some(Availability::Known)
    );
    assert_rejected(
        &mut sim,
        actor,
        command.clone(),
        "no room for purchased unit",
    );

    sim.game.players.get_mut(actor).unwrap().alive = false;
    assert_rejected(&mut sim, actor, command, "player eliminated");
}

#[test]
fn warrior_monk_preflight_uses_holy_site_and_center_and_factory_can_use_encampment() {
    let Fixture {
        mut sim,
        actor,
        city,
        center,
        site,
        ..
    } = fixture();
    let starting_warrior = sim
        .game
        .units
        .iter()
        .find_map(|(id, unit)| {
            (unit.owner == actor && unit.kind == UnitKind::Warrior).then_some(id)
        })
        .unwrap();
    sim.game.units.remove(starting_warrior);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .units
        .retain(|id| *id != starting_warrior);
    let holy_site = sim.game.districts.get(site).unwrap().plot;
    let encampment = *sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .find(|&&plot| plot != center && plot != holy_site)
        .unwrap();
    let district = sim.game.districts.insert(District {
        city,
        plot: encampment,
        kind: DistrictKind::Encampment,
        ..Default::default()
    });
    let tile = sim.game.board.get_mut(encampment).unwrap();
    tile.district = Some(district);
    tile.terrain = Terrain::Grassland;
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);

    // Religious units use a different map layer from the Warrior Monk.
    add_unit(&mut sim.game, actor, holy_site, UnitKind::Guru);
    let command = order(city, UnitKind::WarriorMonk);
    let mut preferred = branch(&sim);
    preferred.execute(actor, command.clone()).unwrap();
    assert_eq!(
        purchased(&preferred, UnitKind::WarriorMonk).1.plot,
        holy_site
    );

    let mut fallback = branch(&sim);
    add_unit(&mut fallback.game, actor, holy_site, UnitKind::Warrior);
    fallback.execute(actor, command.clone()).unwrap();
    assert_eq!(purchased(&fallback, UnitKind::WarriorMonk).1.plot, center);
    add_unit(&mut sim.game, actor, center, UnitKind::Warrior);

    let mut blocked = branch(&sim);
    add_unit(&mut blocked.game, actor, holy_site, UnitKind::Warrior);
    assert_eq!(
        offer(&blocked, actor, city, UnitKind::WarriorMonk),
        Some(Availability::Known)
    );
    assert_rejected(
        &mut blocked,
        actor,
        command.clone(),
        "no room for purchased unit",
    );

    sim.game
        .systems
        .air
        .fallout
        .insert(holy_site, sim.game.turn + 1);
    sim.execute(actor, command).unwrap();
    assert_eq!(purchased(&sim, UnitKind::WarriorMonk).1.plot, encampment);
}

#[test]
fn religious_purchase_uses_its_own_layer_and_retains_a_paid_unplaced_unit() {
    let Fixture {
        mut sim,
        actor,
        city,
        center,
        site,
        religion,
    } = fixture();
    let holy_site = sim.game.districts.get(site).unwrap().plot;
    add_unit(&mut sim.game, actor, holy_site, UnitKind::Builder);
    let command = order(city, UnitKind::Missionary);
    let mut layered = branch(&sim);
    layered.execute(actor, command.clone()).unwrap();
    assert_eq!(purchased(&layered, UnitKind::Missionary).1.plot, holy_site);

    let mut fallback = branch(&sim);
    add_unit(&mut fallback.game, actor, holy_site, UnitKind::Guru);
    fallback.execute(actor, command.clone()).unwrap();
    assert_eq!(purchased(&fallback, UnitKind::Missionary).1.plot, center);

    let mut occupied = branch(&sim);
    let rival = occupied.game.players.ids().find(|&id| id != actor).unwrap();
    occupied.game.diplomacy.relation_mut(actor, rival).at_war = true;
    add_unit(&mut occupied.game, rival, holy_site, UnitKind::Warrior);
    add_unit(&mut occupied.game, actor, center, UnitKind::Guru);
    assert_eq!(
        offer(&occupied, actor, city, UnitKind::Missionary),
        Some(Availability::Known)
    );
    assert_rejected(
        &mut occupied,
        actor,
        command.clone(),
        "no room for purchased unit",
    );

    sim.game
        .systems
        .air
        .fallout
        .insert(holy_site, sim.game.turn + 1);
    let mut occupied_fallback = branch(&sim);
    add_unit(&mut occupied_fallback.game, actor, center, UnitKind::Guru);
    occupied_fallback.execute(actor, command.clone()).unwrap();
    assert_eq!(
        purchased(&occupied_fallback, UnitKind::Missionary).1.plot,
        center
    );

    sim.game.board.get_mut(center).unwrap().terrain = Terrain::Mountain;
    let cost = religion::purchase_cost(&sim.rules, &sim.game, city, UnitKind::Missionary).unwrap();
    let before_faith = sim.game.players.get(actor).unwrap().faith.hundredths();
    sim.execute(actor, command).unwrap();
    assert_eq!(
        sim.game.players.get(actor).unwrap().faith.hundredths(),
        before_faith - cost
    );
    assert!(
        sim.game
            .units
            .iter()
            .all(|(_, unit)| unit.kind != UnitKind::Missionary)
    );

    let snapshot = sim.snapshot_json().unwrap();
    let loaded = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
    assert_eq!(loaded.snapshot_json().unwrap(), snapshot);
    let value: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let unplaced = value["game"]["units"]["unplaced"].as_object().unwrap();
    assert_eq!(unplaced.len(), 1);
    let unit = unplaced.values().next().unwrap();
    assert_eq!(unit["kind"], "missionary");
    assert_eq!(unit["religion"], serde_json::to_value(religion).unwrap());
}

#[test]
fn inquisitor_uses_the_buyers_launch_and_the_citys_majority() {
    let Fixture {
        mut sim,
        actor,
        city,
        religion,
        ..
    } = fixture();
    let rival = sim.game.players.ids().find(|&id| id != actor).unwrap();
    let local_faith = sim.game.world.religions.insert(Religion {
        founder: rival,
        name: "Rival faith".into(),
        beliefs: Default::default(),
        holy_city: None,
    });
    religion::force_majority(&mut sim.game, city, local_faith);
    sim.game.systems.religion.inquisitions.insert(local_faith);
    let command = order(city, UnitKind::Inquisitor);
    assert_eq!(offer(&sim, actor, city, UnitKind::Inquisitor), None);
    assert_rejected(
        &mut sim,
        actor,
        command.clone(),
        "has not launched an inquisition",
    );

    sim.game.systems.religion.inquisitions.insert(religion);
    assert_eq!(
        offer(&sim, actor, city, UnitKind::Inquisitor),
        Some(Availability::Known)
    );
    sim.execute(actor, command).unwrap();
    assert_eq!(
        purchased(&sim, UnitKind::Inquisitor).1.religion,
        Some(local_faith)
    );
}
