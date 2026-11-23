use c6_sim::{
    Command, Simulator,
    action_space::{ActionFamily, Availability},
    ids::*,
    model::{District, Game, Religion, Terrain, Unit},
    religion::{self, Command as ReligionCommand},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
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
        kind: "holy_site".into(),
        buildings: ["shrine".into(), "temple".into()].into(),
        ..Default::default()
    });
    sim.game.board.get_mut(plot).unwrap().district = Some(site);
    sim.game.cities.get_mut(city).unwrap().districts.push(site);
    let religion = sim.game.world.religions.insert(Religion {
        founder: actor,
        name: "Local religion".into(),
        beliefs: ["warrior_monks".into()].into(),
        holy_city: Some(city),
    });
    let owner = sim.game.players.get_mut(actor).unwrap();
    owner.religion = Some(religion);
    owner.faith = 100_000;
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
        center,
        religion,
        ..
    } = fixture();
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
        ("guru", 10_000),
        ("inquisitor", 10_000),
        ("warrior_monk", 20_000),
    ] {
        let mut candidate = branch(&sim);
        let command = order(city, kind);
        candidate.game.players.get_mut(actor).unwrap().faith = expected - 1;
        assert_eq!(offer(&candidate, actor, city, kind), None, "{kind}");
        assert_rejected(&mut candidate, actor, command.clone(), "insufficient faith");
        candidate.game.players.get_mut(actor).unwrap().faith = expected;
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
            candidate.game.players.get(actor).unwrap().faith,
            0,
            "{kind}"
        );
        assert_eq!(
            candidate.game.systems.religion.purchase_counts[&actor][kind],
            1
        );
        let (_, unit) = purchased(&candidate, kind);
        assert_eq!(unit.religion, Some(religion));
        let recorded_melee = candidate.game.systems.tactics.strongest_melee[&actor];
        if kind == "warrior_monk" {
            assert_eq!(recorded_melee, candidate.rules.units[kind].melee);
        } else {
            assert_eq!(unit.plot, center);
            assert_eq!(recorded_melee, opening_melee, "{kind}");
        }
    }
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
    d.kind = "lavra".into();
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
    assert_eq!(offer(&sim, actor, city, "apostle"), None);
    assert_rejected(&mut sim, actor, command.clone(), "active Holy Site");
    let d = sim.game.districts.get_mut(site).unwrap();
    d.pillaged = false;
    d.buildings.set_pillaged("prasat", true);
    assert_eq!(offer(&sim, actor, city, "apostle"), None);
    assert_eq!(
        offer(&sim, actor, city, "missionary"),
        Some(Availability::Known)
    );
    assert_rejected(&mut sim, actor, command.clone(), "active Holy Site");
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

    add_unit(&mut sim.game, actor, center, "guru");
    assert_eq!(offer(&sim, actor, city, "apostle"), None);
    assert_rejected(
        &mut sim,
        actor,
        command.clone(),
        "religious unit occupies city",
    );

    sim.game.players.get_mut(actor).unwrap().alive = false;
    assert_rejected(&mut sim, actor, command, "player eliminated");
}

#[test]
fn warrior_monk_deployment_keeps_hidden_neighbor_occupancy_conditional() {
    let Fixture {
        mut sim,
        actor,
        city,
        center,
        religion,
        ..
    } = fixture();
    let [hidden, later, ..] = sim.game.board.neighbors(center)[..] else {
        panic!("expected at least two neighboring plots");
    };
    for p in sim.game.board.neighbors(center) {
        let plot = sim.game.board.get_mut(p).unwrap();
        plot.terrain = if p == hidden || p == later {
            Terrain::Grassland
        } else {
            Terrain::Mountain
        };
        plot.owner = (p != hidden).then_some(actor);
    }
    let warrior = sim
        .game
        .units
        .iter_mut()
        .find(|(_, u)| u.owner == actor && u.kind == "warrior")
        .unwrap()
        .1;
    warrior.plot = center;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let p = sim.game.players.get_mut(actor).unwrap();
    p.visible.remove(&hidden);
    p.visible.insert(later);
    let command = order(city, "warrior_monk");
    assert_eq!(
        offer(&sim, actor, city, "warrior_monk"),
        Some(Availability::Known)
    );
    let mut both_available = branch(&sim);
    both_available.execute(actor, command.clone()).unwrap();
    let (_, monk) = purchased(&both_available, "warrior_monk");
    assert_eq!((monk.plot, monk.religion), (hidden, Some(religion)));

    add_unit(&mut sim.game, actor, later, "warrior");
    let conditional = offer(&sim, actor, city, "warrior_monk");
    assert!(matches!(
        conditional,
        Some(Availability::Conditional { .. })
    ));
    let mut hidden_clear = branch(&sim);
    hidden_clear.execute(actor, command.clone()).unwrap();
    let (_, monk) = purchased(&hidden_clear, "warrior_monk");
    assert_eq!(monk.plot, hidden);

    let foreign = sim.game.players.ids().find(|&id| id != actor).unwrap();
    add_unit(&mut sim.game, foreign, hidden, "builder");
    assert_eq!(offer(&sim, actor, city, "warrior_monk"), conditional);
    assert_rejected(
        &mut sim,
        actor,
        command.clone(),
        "no legal Warrior Monk deployment",
    );
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(offer(&sim, actor, city, "warrior_monk"), None);
    assert_rejected(&mut sim, actor, command, "no legal Warrior Monk deployment");
}

#[test]
fn checked_apostle_purchase_replays_the_price_and_promotion_draws_from_snapshot() {
    let Fixture {
        mut sim,
        actor,
        city,
        center,
        religion,
        ..
    } = fixture();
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
    let price = 28_700;
    assert_eq!(
        religion::purchase_cost(&sim.rules, &sim.game, city, "apostle"),
        Some(price)
    );
    sim.game.players.get_mut(actor).unwrap().faith = price;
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
    assert_eq!(sim.game.players.get(actor).unwrap().faith, 0);
    assert_eq!(
        sim.game.systems.religion.purchase_counts[&actor]["apostle"],
        3
    );
    let after = sim.snapshot_json().unwrap();
    assert_eq!(after, replay.snapshot_json().unwrap());
    let loaded = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &after).unwrap();
    let (id, apostle) = purchased(&loaded, "apostle");
    assert_eq!((apostle.plot, apostle.religion), (center, Some(religion)));
    assert_eq!(
        religion::promotion_choices(&loaded.game, id),
        expected_promotions
    );
    assert_eq!(loaded.game.rng, expected_rng);
}
