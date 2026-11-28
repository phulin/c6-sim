use c6_sim::model::DistrictKind;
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
    p.civilization = "rome".into();
    p.leader = "trajan".into();
    let mut sim = Simulator::new(rules, game).unwrap();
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
    let c = sim.game.cities.get(city).unwrap();
    let center = c.plot;
    let plot = *c.territory.iter().find(|&&p| p != center).unwrap();
    let site = sim.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::HolySite,
        buildings: ["shrine".into(), "temple".into()].into(),
        ..Default::default()
    });
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.district = Some(site);
    tile.terrain = Terrain::Grassland;
    sim.game.cities.get_mut(city).unwrap().districts.push(site);
    let religion = sim.game.world.religions.insert(Religion {
        founder: actor,
        name: "Local religion".into(),
        beliefs: ["warrior_monks".into()].into(),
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

fn purchased<'a>(sim: &'a Simulator, kind: &str) -> (UnitId, &'a Unit) {
    sim.game.units.iter().find(|(_, u)| u.kind == kind).unwrap()
}

fn order(city: CityId, kind: &str) -> Command {
    Command::System(SystemCommand::Religion(ReligionCommand::Purchase {
        city,
        kind: kind.into(),
    }))
}

fn offer(sim: &Simulator, actor: PlayerId, city: CityId, kind: &str) -> Option<Availability> {
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    let purchase = ReligionCommand::Purchase {
        city,
        kind: kind.into(),
    };
    view.religion_city_options(city)
        .into_iter()
        .find_map(|family| match family.choices {
            ActionFamily::Religion(commands) if commands.contains(&purchase) => {
                Some(family.availability)
            }
            _ => None,
        })
}

fn add_unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: &str) {
    let unit = game.units.insert(Unit {
        owner,
        plot,
        kind: kind.into(),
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
fn stock_purchases_share_rules_quotes_and_checked_spending() {
    let Fixture {
        mut sim,
        actor,
        city,
        site,
        religion,
        ..
    } = fixture();
    let holy_site = sim.game.districts.get(site).unwrap().plot;
    assert_eq!(offer(&sim, actor, city, "inquisitor"), None);
    assert_rejected(
        &mut sim,
        actor,
        order(city, "inquisitor"),
        "has not launched an inquisition",
    );
    sim.game.systems.religion.inquisitions.insert(religion);
    let opening_melee = sim.game.systems.tactics.strongest_melee[&actor];
    for (kind, expected) in [
        ("missionary", 15_000),
        ("apostle", 40_000),
        ("guru", 24_000),
        ("inquisitor", 15_000),
        ("warrior_monk", 20_000),
    ] {
        let mut candidate = branch(&sim);
        let command = order(city, kind);
        candidate.game.players.get_mut(actor).unwrap().faith = (expected - 1).into();
        assert_eq!(offer(&candidate, actor, city, kind), None, "{kind}");
        assert_rejected(&mut candidate, actor, command.clone(), "insufficient faith");
        candidate.game.players.get_mut(actor).unwrap().faith = expected.into();
        assert_eq!(
            religion::purchase_cost(&candidate.rules, &candidate.game, city, kind),
            Some(expected),
            "{kind}"
        );
        assert_eq!(
            offer(&candidate, actor, city, kind),
            Some(Availability::Known)
        );
        candidate.execute(actor, command).unwrap();
        assert_eq!(
            candidate
                .game
                .players
                .get(actor)
                .unwrap()
                .faith
                .hundredths(),
            0,
            "{kind}"
        );
        if kind != "warrior_monk" {
            assert_eq!(
                candidate
                    .game
                    .players
                    .get(actor)
                    .unwrap()
                    .unit_construction_counts[&kind.into()],
                1
            );
        }
        let (_, unit) = purchased(&candidate, kind);
        assert_eq!(unit.religion, Some(religion));
        assert_eq!(unit.plot, holy_site);
        assert!(unit.movement.is_empty());
        let recorded_melee = candidate.game.systems.tactics.strongest_melee[&actor];
        if kind == "warrior_monk" {
            assert_eq!(recorded_melee, candidate.rules.units[kind].melee);
        } else {
            assert_eq!(recorded_melee, opening_melee, "{kind}");
        }
    }
}

#[test]
fn online_missionary_uses_the_founders_holy_order_in_a_converted_city() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};
    let Fixture {
        mut sim,
        actor,
        city,
        religion: founded,
        ..
    } = fixture();
    sim.game.systems.environment.speed_percent = 50;
    sim.game.systems.congress.active.push(Enactment {
        resolution: Resolution::MercenaryCompanies,
        side: Side::B,
        target: Target::Currency("faith".into()),
        expires: sim.game.turn + 1,
    });
    let foreign = sim.game.world.religions.insert(Religion {
        founder: sim.game.players.ids().find(|&id| id != actor).unwrap(),
        name: "Foreign religion".into(),
        ..Default::default()
    });
    religion::force_majority(&mut sim.game, city, foreign);
    assert_eq!(
        religion::purchase_cost(&sim.rules, &sim.game, city, "missionary"),
        Some(7_000)
    );

    sim.game
        .world
        .religions
        .get_mut(founded)
        .unwrap()
        .beliefs
        .insert("holy_order".into());
    sim.game.players.get_mut(actor).unwrap().government = "theocracy".into();
    assert_eq!(
        religion::purchase_cost(&sim.rules, &sim.game, city, "missionary"),
        Some(4_000)
    );
    let command = order(city, "missionary");
    sim.game.players.get_mut(actor).unwrap().faith =
        religion::FaithBalance::from_raw_q8(40 * 256 - 1);
    assert_eq!(offer(&sim, actor, city, "missionary"), None);
    assert_rejected(&mut sim, actor, command.clone(), "insufficient faith");
    sim.game.players.get_mut(actor).unwrap().faith =
        religion::FaithBalance::from_raw_q8(40 * 256 + 1);
    assert_eq!(
        offer(&sim, actor, city, "missionary"),
        Some(Availability::Known)
    );
    sim.execute(actor, command).unwrap();
    assert_eq!(purchased(&sim, "missionary").1.religion, Some(foreign));
    assert_eq!(sim.game.players.get(actor).unwrap().faith.raw_q8(), 1);
}

#[test]
fn worship_building_faith_discount_follows_the_religions_founder() {
    use c6_sim::{engine::Currency, model::Production, query};
    let Fixture {
        mut sim,
        actor,
        city,
        ..
    } = fixture();
    let founder = sim.game.players.ids().find(|&id| id != actor).unwrap();
    let player = sim.game.players.get_mut(founder).unwrap();
    player.civilization = "arabia".into();
    player.leader = "saladin".into();
    let faith = sim.game.world.religions.insert(Religion {
        founder,
        name: "Worship".into(),
        beliefs: ["mosque".into()].into(),
        ..Default::default()
    });
    sim.game.players.get_mut(founder).unwrap().religion = Some(faith);
    religion::force_majority(&mut sim.game, city, faith);
    let item = Production::Building("mosque".into());
    let cost =
        |sim: &Simulator| query::purchase_cost(&sim.rules, &sim.game, actor, city, &item, true);
    assert_eq!(cost(&sim), Some(3_500));

    sim.game.players.get_mut(actor).unwrap().government = "theocracy".into();
    assert_eq!(cost(&sim), Some(0));
    sim.game.players.get_mut(actor).unwrap().faith = religion::FaithBalance::from_raw_q8(1);
    let command = Command::Purchase {
        city,
        item: item.clone(),
        currency: Currency::Faith,
    };
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    sim.execute(actor, command).unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().faith.raw_q8(), 1);

    let player = sim.game.players.get_mut(actor).unwrap();
    player.civilization = "arabia".into();
    player.leader = "saladin".into();
    let player = sim.game.players.get_mut(founder).unwrap();
    player.civilization = "rome".into();
    player.leader = "trajan".into();
    assert_eq!(cost(&sim), Some(32_000));
}

#[test]
fn authored_religious_purchase_deploys_at_city_center_with_movement() {
    let Fixture {
        mut sim,
        actor,
        city,
        center,
        ..
    } = fixture();
    Arc::make_mut(&mut sim.rules).id = "authored-religious-purchase".into();
    sim.game.ruleset_id.clone_from(&sim.rules.id);
    sim.execute(actor, order(city, "missionary")).unwrap();
    let (_, unit) = purchased(&sim, "missionary");
    assert_eq!(unit.plot, center);
    assert!(!unit.movement.is_empty());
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
    d.buildings.remove("temple");
    d.buildings.install("prasat".into());
    let command = order(city, "apostle");
    assert_eq!(
        offer(&sim, actor, city, "apostle"),
        Some(Availability::Known)
    );
    sim.validate(actor, &command).unwrap();
    let mut rules_without_apostles = (*sim.rules).clone();
    rules_without_apostles.units.remove("apostle");
    let mut uninstalled = Simulator {
        rules: Arc::new(rules_without_apostles),
        game: sim.game.clone(),
    };
    assert_eq!(offer(&uninstalled, actor, city, "apostle"), None);
    assert_rejected(
        &mut uninstalled,
        actor,
        command.clone(),
        "unsupported religious unit",
    );

    sim.game.districts.get_mut(site).unwrap().pillaged = true;
    assert_eq!(
        offer(&sim, actor, city, "apostle"),
        Some(Availability::Known)
    );
    let mut pillaged_site = branch(&sim);
    pillaged_site.execute(actor, command.clone()).unwrap();
    assert_eq!(purchased(&pillaged_site, "apostle").1.plot, center);
    let d = sim.game.districts.get_mut(site).unwrap();
    d.pillaged = false;
    d.buildings.set_pillaged("prasat", true);
    assert_eq!(offer(&sim, actor, city, "apostle"), None);
    assert_eq!(
        offer(&sim, actor, city, "missionary"),
        Some(Availability::Known)
    );
    assert_rejected(&mut sim, actor, command.clone(), "intact Temple");
    sim.game
        .districts
        .get_mut(site)
        .unwrap()
        .buildings
        .set_pillaged("prasat", false);

    let state = sim.game.cities.get_mut(city).unwrap();
    state.religious_pressure.clear();
    religion::recompute_followers(state);
    assert_eq!(offer(&sim, actor, city, "apostle"), None);
    assert_rejected(&mut sim, actor, command.clone(), "majority religion");
    religion::force_majority(&mut sim.game, city, religion);

    let holy_site = sim.game.districts.get(site).unwrap().plot;
    add_unit(&mut sim.game, actor, center, "guru");
    add_unit(&mut sim.game, actor, holy_site, "missionary");
    assert_eq!(
        offer(&sim, actor, city, "apostle"),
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
        .find_map(|(id, unit)| (unit.owner == actor && unit.kind == "warrior").then_some(id))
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
    add_unit(&mut sim.game, actor, holy_site, "guru");
    let command = order(city, "warrior_monk");
    let mut preferred = branch(&sim);
    preferred.execute(actor, command.clone()).unwrap();
    assert_eq!(purchased(&preferred, "warrior_monk").1.plot, holy_site);

    let mut fallback = branch(&sim);
    add_unit(&mut fallback.game, actor, holy_site, "warrior");
    fallback.execute(actor, command.clone()).unwrap();
    assert_eq!(purchased(&fallback, "warrior_monk").1.plot, center);
    add_unit(&mut sim.game, actor, center, "warrior");

    let mut blocked = branch(&sim);
    add_unit(&mut blocked.game, actor, holy_site, "warrior");
    assert_eq!(
        offer(&blocked, actor, city, "warrior_monk"),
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
    assert_eq!(purchased(&sim, "warrior_monk").1.plot, encampment);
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
    add_unit(&mut sim.game, actor, holy_site, "builder");
    let command = order(city, "missionary");
    let mut layered = branch(&sim);
    layered.execute(actor, command.clone()).unwrap();
    assert_eq!(purchased(&layered, "missionary").1.plot, holy_site);

    let mut fallback = branch(&sim);
    add_unit(&mut fallback.game, actor, holy_site, "guru");
    fallback.execute(actor, command.clone()).unwrap();
    assert_eq!(purchased(&fallback, "missionary").1.plot, center);

    let mut occupied = branch(&sim);
    let rival = occupied.game.players.ids().find(|&id| id != actor).unwrap();
    occupied.game.diplomacy.relation_mut(actor, rival).at_war = true;
    add_unit(&mut occupied.game, rival, holy_site, "warrior");
    add_unit(&mut occupied.game, actor, center, "guru");
    assert_eq!(
        offer(&occupied, actor, city, "missionary"),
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
    add_unit(&mut occupied_fallback.game, actor, center, "guru");
    occupied_fallback.execute(actor, command.clone()).unwrap();
    assert_eq!(purchased(&occupied_fallback, "missionary").1.plot, center);

    sim.game.board.get_mut(center).unwrap().terrain = Terrain::Mountain;
    let cost = religion::purchase_cost(&sim.rules, &sim.game, city, "missionary").unwrap();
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
            .all(|(_, unit)| unit.kind != "missionary")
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
    let command = order(city, "inquisitor");
    assert_eq!(offer(&sim, actor, city, "inquisitor"), None);
    assert_rejected(
        &mut sim,
        actor,
        command.clone(),
        "has not launched an inquisition",
    );

    sim.game.systems.religion.inquisitions.insert(religion);
    assert_eq!(
        offer(&sim, actor, city, "inquisitor"),
        Some(Availability::Known)
    );
    sim.execute(actor, command).unwrap();
    assert_eq!(purchased(&sim, "inquisitor").1.religion, Some(local_faith));
}

#[test]
fn checked_apostle_purchase_replays_the_price_and_promotion_draws_from_snapshot() {
    let Fixture {
        mut sim,
        actor,
        city,
        site,
        religion,
        ..
    } = fixture();
    let holy_site = sim.game.districts.get(site).unwrap().plot;
    sim.game
        .world
        .religions
        .get_mut(religion)
        .unwrap()
        .beliefs
        .insert("holy_order".into());
    let count = sim
        .game
        .systems
        .religion
        .purchase_counts
        .entry(actor)
        .or_default();
    count.insert("apostle".into(), 2);
    let price = 32_000;
    assert_eq!(
        religion::purchase_cost(&sim.rules, &sim.game, city, "apostle"),
        Some(price)
    );
    sim.game.players.get_mut(actor).unwrap().faith = price.into();
    let before = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &before).unwrap();
    let command = order(city, "apostle");
    let mut expected_rng = sim.game.rng.clone();
    let mut pool = religion::apostle_promotions().to_vec();
    let expected_promotions: Vec<_> = (0..3)
        .map(|_| {
            let draw = expected_rng.gameplay.below(pool.len() as u32).unwrap();
            pool.remove(draw as usize)
        })
        .collect();
    assert_eq!(
        offer(&sim, actor, city, "apostle"),
        Some(Availability::Known)
    );
    sim.validate(actor, &command).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.execute(actor, command.clone()).unwrap();
    replay.execute(actor, command).unwrap();
    assert_eq!(sim.game.rng, expected_rng);
    assert_eq!(sim.game.players.get(actor).unwrap().faith.hundredths(), 0);
    assert_eq!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .unit_construction_counts[&"apostle".into()],
        3
    );
    assert!(
        !sim.game
            .systems
            .religion
            .purchase_counts
            .contains_key(&actor)
    );
    let after = sim.snapshot_json().unwrap();
    assert_eq!(after, replay.snapshot_json().unwrap());
    let loaded = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &after).unwrap();
    let (id, apostle) = purchased(&loaded, "apostle");
    assert_eq!(
        (apostle.plot, apostle.religion),
        (holy_site, Some(religion))
    );
    assert_eq!(
        religion::promotion_choices(&loaded.game, id),
        expected_promotions
    );
    assert_eq!(loaded.game.rng, expected_rng);
}
