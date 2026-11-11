use c6_sim::{
    content::stock_ruleset,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics::{self, Command, PillageTarget},
};
fn fixture() -> (Ruleset, Game) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.units = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    for p in &mut g.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.hills = false;
        p.owner = None;
        p.city = None;
        p.district = None;
        p.improvement = None;
    }
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (r, g)
}
fn unit(g: &mut Game, owner: u32, kind: &str, plot: u32) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot: PlotId(plot),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        charges: 3,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn act(r: &Ruleset, g: &mut Game, c: Command) {
    assert!(tactics::validate(r, g, PlayerId(0), &c).is_ok(), "{c:?}");
    tactics::apply(r, g, PlayerId(0), c);
}
#[test]
fn pillage_rewards_cost_and_repair_preserve_rng() {
    let (r, mut g) = fixture();
    let u = unit(&mut g, 0, "warrior", 0);
    let tile = g.board.get_mut(PlotId(0)).unwrap();
    tile.owner = Some(PlayerId(1));
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    let before = g.rng.clone();
    let gold = g.players.get(PlayerId(0)).unwrap().gold;
    act(
        &r,
        &mut g,
        Command::Pillage {
            unit: u,
            target: PillageTarget::Improvement,
        },
    );
    assert!(
        g.board
            .get(PlotId(0))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(
        g.units.get(u).unwrap().movement,
        c6_sim::MovementPoints::from_whole(1)
    );
    assert_eq!(g.players.get(PlayerId(0)).unwrap().gold, gold + 5000);
    assert_eq!(g.rng, before);
    assert!(
        tactics::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Pillage {
                unit: u,
                target: PillageTarget::Improvement
            }
        )
        .is_err()
    );
    g.board.get_mut(PlotId(0)).unwrap().owner = Some(PlayerId(0));
    let b = unit(&mut g, 0, "builder", 0);
    act(
        &r,
        &mut g,
        Command::Repair {
            unit: b,
            target: PillageTarget::Improvement,
        },
    );
    assert!(
        !g.board
            .get(PlotId(0))
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert_eq!(g.units.get(b).unwrap().charges, 3);
    assert_eq!(g.rng, before);
}
#[test]
fn buildings_pillaged_before_district_and_persist_repair() {
    let (r, mut g) = fixture();
    let u = unit(&mut g, 0, "warrior", 0);
    let c = g.cities.insert(City {
        owner: PlayerId(1),
        plot: PlotId(5),
        ..Default::default()
    });
    let d = g.districts.insert(District {
        city: c,
        plot: PlotId(0),
        kind: "campus".into(),
        buildings: ["library".into()].into(),
        construction: Default::default(),
        construction_cost: 5400,
        pillaged: false,
    });
    let tile = g.board.get_mut(PlotId(0)).unwrap();
    tile.owner = Some(PlayerId(1));
    tile.district = Some(d);
    let cmd = Command::Pillage {
        unit: u,
        target: PillageTarget::District,
    };
    assert!(tactics::validate(&r, &g, PlayerId(0), &cmd).is_err());
    act(
        &r,
        &mut g,
        Command::Pillage {
            unit: u,
            target: PillageTarget::Building("library".into()),
        },
    );
    assert!(!g.districts.get(d).unwrap().buildings.contains("library"));
    assert!(g.systems.tactics.pillaged_buildings[&d].contains("library"));
    g = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
    act(&r, &mut g, cmd);
    assert!(g.districts.get(d).unwrap().pillaged);
    {
        let city = g.cities.get_mut(c).unwrap();
        city.districts.push(d);
        city.population = 1;
        city.loyalty = 100;
        city.hp = 200;
    }
    g.cities
        .get_mut(c)
        .unwrap()
        .territory
        .extend([PlotId(0), PlotId(5)]);
    g.players.get_mut(PlayerId(1)).unwrap().cities.push(c);
    c6_sim::engine::transfer_city(&mut g, c, PlayerId(0)).unwrap();
    let b = unit(&mut g, 0, "builder", 0);
    for target in [
        PillageTarget::District,
        PillageTarget::Building("library".into()),
    ] {
        assert!(
            tactics::validate(&r, &g, PlayerId(0), &Command::Repair { unit: b, target }).is_err()
        );
    }
    let mut sim = c6_sim::engine::Simulator {
        rules: std::sync::Arc::new(r),
        game: g,
    };
    for target in [
        tactics::RepairTarget::District(d),
        tactics::RepairTarget::Building {
            district: d,
            building: "library".into(),
        },
    ] {
        sim.game.active_player = PlayerId(0);
        let city = sim.game.cities.get_mut(c).unwrap();
        city.production = None;
        city.production_bank = Default::default();
        loop {
            let decision = sim.decision();
            let choice = decision.legal_commands.iter().find(|command| {
                matches!(
                    command,
                    c6_sim::engine::Command::ChooseResearch { .. }
                        | c6_sim::engine::Command::ChooseCivic { .. }
                ) && decision.is_required_command(command)
            });
            let Some(choice) = choice else { break };
            sim.execute(PlayerId(0), choice.clone()).unwrap();
        }
        let production = Production::Repair(target.clone());
        sim.execute(
            PlayerId(0),
            c6_sim::engine::Command::SetProduction {
                city: c,
                production,
            },
        )
        .unwrap();
        let cost = tactics::repair_cost(&sim.rules, &sim.game, c, &target).unwrap();
        c6_sim::production::add(&sim.rules, &mut sim.game, c, cost).unwrap();
        sim.execute(PlayerId(0), c6_sim::engine::Command::EndTurn)
            .unwrap();
    }
    let g = sim.game;
    assert!(g.districts.get(d).unwrap().buildings.contains("library"));
}
#[test]
fn captured_settler_preserves_kind_and_clears_camp_on_entry() {
    let (r, mut g) = fixture();
    let warrior = unit(&mut g, 0, "warrior", 0);
    let to = g.board.neighbors(PlotId(0))[0];
    let settler = unit(&mut g, 1, "settler", to.0);
    g.world.camps.insert(to, c6_sim::npc::Camp::default());
    let before = g.rng.clone();
    act(
        &r,
        &mut g,
        Command::CaptureCivilian {
            unit: warrior,
            target: settler,
        },
    );
    assert_eq!(g.units.get(settler).unwrap().owner, PlayerId(0));
    assert_eq!(g.units.get(settler).unwrap().kind, "settler");
    assert!(!g.players.get(PlayerId(1)).unwrap().units.contains(&settler));
    assert!(!g.world.camps.contains_key(&to));
    assert_eq!(g.rng, before);
}
#[test]
fn formation_unlock_bonus_and_escort_cleanup() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, "warrior", 0);
    let to = g.board.neighbors(PlotId(0))[0];
    let b = unit(&mut g, 0, "warrior", to.0);
    let cmd = Command::FormFormation { unit: a, other: b };
    assert!(tactics::validate(&r, &g, PlayerId(0), &cmd).is_err());
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .insert("nationalism".into());
    act(&r, &mut g, cmd);
    assert!(!g.units.contains(b));
    assert_eq!(tactics::combat_bonus(&r, &g, a, None, true, false), 10);
    let c = unit(&mut g, 0, "builder", 0);
    act(
        &r,
        &mut g,
        Command::LinkEscort {
            military: a,
            civilian: c,
        },
    );
    assert_eq!(tactics::escort(&g, c), Some(a));
    g.units.remove(a);
    tactics::cleanup(&mut g);
    assert_eq!(tactics::escort(&g, c), None);
    assert!(!g.systems.tactics.units.contains_key(&a));
}
#[test]
fn class_promotions_are_explicit_and_conditional() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, "warrior", 0);
    let b = unit(&mut g, 1, "warrior", 1);
    g.units.get_mut(a).unwrap().experience = 15;
    act(
        &r,
        &mut g,
        Command::Promote {
            unit: a,
            promotion: "tortoise".into(),
        },
    );
    assert_eq!(tactics::combat_bonus(&r, &g, a, Some(b), false, true), 10);
    assert_eq!(tactics::combat_bonus(&r, &g, a, Some(b), true, false), 0);
    g.units.get_mut(a).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    g.units.get_mut(a).unwrap().experience = 50;
    assert!(
        tactics::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Promote {
                unit: a,
                promotion: "volley".into()
            }
        )
        .is_err()
    );
}
#[test]
fn city_attack_visibility_rng_and_turn_reset() {
    let (r, mut g) = fixture();
    let c = g.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(0),
        walls: 100,
        hp: 200,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().cities.push(c);
    let to = g.board.neighbors(PlotId(0))[0];
    let enemy = unit(&mut g, 1, "warrior", to.0);
    let cmd = Command::CityRangedAttack {
        city: c,
        target: enemy,
    };
    g.players.get_mut(PlayerId(0)).unwrap().visible.remove(&to);
    let rng = g.rng.clone();
    assert!(!tactics::legal_commands(&r, &g, PlayerId(0)).contains(&cmd));
    assert_eq!(rng, g.rng);
    g.players.get_mut(PlayerId(0)).unwrap().visible.insert(to);
    act(&r, &mut g, cmd.clone());
    assert_ne!(rng.gameplay, g.rng.gameplay);
    assert_eq!(rng.policy, g.rng.policy);
    assert_eq!(rng.map, g.rng.map);
    assert!(g.units.get(enemy).unwrap().hp < 100);
    assert!(tactics::validate(&r, &g, PlayerId(0), &cmd).is_err());
    tactics::on_player_turn(&r, &mut g, PlayerId(0));
    assert!(tactics::validate(&r, &g, PlayerId(0), &cmd).is_ok());
}
#[test]
fn invalid_action_never_mutates() {
    let (r, mut g) = fixture();
    let before = serde_json::to_string(&g).unwrap();
    tactics::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::Pillage {
            unit: UnitId(999),
            target: PillageTarget::Improvement,
        },
    );
    assert_eq!(serde_json::to_string(&g).unwrap(), before);
}

#[test]
fn roads_stop_discount_and_repair_restores_it() {
    let (r, mut g) = fixture();
    let id = unit(&mut g, 0, "warrior", 0);
    let to = g.board.neighbors(PlotId(0))[0];
    for p in [PlotId(0), to] {
        let tile = g.board.get_mut(p).unwrap();
        tile.road = c6_sim::RouteTier::Ancient;
        tile.owner = Some(PlayerId(1));
        tile.hills = true;
    }
    assert_eq!(
        c6_sim::query::movement_cost(&r, &g, id, to).unwrap(),
        c6_sim::MovementPoints::from_whole(1)
    );
    act(
        &r,
        &mut g,
        Command::Pillage {
            unit: id,
            target: PillageTarget::Route,
        },
    );
    assert_eq!(
        c6_sim::query::movement_cost(&r, &g, id, to).unwrap(),
        c6_sim::MovementPoints::from_whole(2)
    );
    let builder = unit(&mut g, 0, "builder", 0);
    g.board.get_mut(PlotId(0)).unwrap().owner = Some(PlayerId(0));
    act(
        &r,
        &mut g,
        Command::Repair {
            unit: builder,
            target: PillageTarget::Route,
        },
    );
    assert_eq!(
        c6_sim::query::movement_cost(&r, &g, id, to).unwrap(),
        c6_sim::MovementPoints::from_whole(1)
    );
}
#[test]
fn snapshot_validation_rejects_invalid_escorts_and_formations() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, "warrior", 0);
    let b = unit(&mut g, 0, "builder", 0);
    act(
        &r,
        &mut g,
        Command::LinkEscort {
            military: a,
            civilian: b,
        },
    );
    assert!(tactics::validate_state(&r, &g).is_ok());
    g.systems.tactics.units.get_mut(&b).unwrap().escort = None;
    assert!(tactics::validate_state(&r, &g).is_err());
    tactics::cleanup(&mut g);
    g.systems.tactics.units.get_mut(&a).unwrap().escort = None;
    g.systems.tactics.units.get_mut(&b).unwrap().formation = 2;
    assert!(tactics::validate_state(&r, &g).is_err());
}
#[test]
fn army_merges_three_and_uses_seventeen_strength() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, "warrior", 0);
    let to = g.board.neighbors(PlotId(0))[0];
    let b = unit(&mut g, 0, "warrior", to.0);
    let next = g.board.neighbors(PlotId(0))[1].0;
    let c = unit(&mut g, 0, "warrior", next);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .extend(["nationalism".into(), "mobilization".into()]);
    act(&r, &mut g, Command::FormFormation { unit: a, other: b });
    g.units.get_mut(a).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    act(&r, &mut g, Command::FormFormation { unit: a, other: c });
    assert_eq!(tactics::formation(&g, a), 3);
    assert_eq!(tactics::combat_bonus(&r, &g, a, None, true, false), 17);
    assert_eq!(g.units.len(), 1);
}
#[test]
fn barbarian_camp_occupant_does_not_clear_own_camp() {
    let (r, mut g) = fixture();
    g.players.get_mut(PlayerId(1)).unwrap().kind = PlayerKind::Barbarian;
    let u = unit(&mut g, 1, "warrior", 0);
    g.world
        .camps
        .insert(PlotId(0), c6_sim::npc::Camp::default());
    let before = g.rng.clone();
    tactics::on_unit_enter(&r, &mut g, u);
    assert!(g.world.camps.contains_key(&PlotId(0)));
    assert_eq!(before, g.rng);
}
