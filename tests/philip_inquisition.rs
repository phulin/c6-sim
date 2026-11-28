//! Public-rules regressions for the approximate GS El Escorial profile.
use c6_sim::model::DistrictKind;
use c6_sim::{
    MovementPoints,
    civilization::{self, Ability, traits::Trait},
    content::stock_ruleset,
    engine::{AttackTarget, Command as EngineCommand, Simulator},
    ids::*,
    model::*,
    religion::{self, Command},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;

const OWNER: PlayerId = PlayerId(0);
const OTHER: PlayerId = PlayerId(1);

fn fixture() -> (Ruleset, Game, [CityId; 2], [ReligionId; 3]) {
    let mut r = stock_ruleset();
    religion::install_rules(&mut r);
    // Same installed typed ability under an unrelated identity proves dispatch.
    let philip = r.leaders["philip_ii"].clone();
    r.leaders.insert("test_inquisitor".into(), philip);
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
        p.civilization.clear();
        p.leader.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
        p.faith = 1_000_000.into();
    }
    g.players.get_mut(OWNER).unwrap().leader = "test_inquisitor".into();
    g.board.cliff_edges.clear();
    for p in &mut g.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.hills = false;
        p.owner = None;
    }
    let plots = [PlotId(10), g.board.neighbors(PlotId(10))[0]];
    let cities = [OWNER, OTHER].map(|owner| {
        let plot = plots[owner.0 as usize];
        let city = g.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population: 6,
            hp: 200,
            ..Default::default()
        });
        let p = g.players.get_mut(owner).unwrap();
        p.cities.push(city);
        p.capital = Some(city);
        let tile = g.board.get_mut(plot).unwrap();
        tile.city = Some(city);
        tile.owner = Some(owner);
        let site = g.districts.insert(District {
            city,
            kind: DistrictKind::HolySite,
            plot,
            buildings: ["shrine".into(), "temple".into()].into(),
            ..Default::default()
        });
        g.cities.get_mut(city).unwrap().districts.push(site);
        city
    });
    let faiths = ["Unit faith", "Founded faith", "Third faith"].map(|name| {
        g.world.religions.insert(Religion {
            founder: OWNER,
            name: name.into(),
            ..Default::default()
        })
    });
    g.players.get_mut(OWNER).unwrap().religion = Some(faiths[1]);
    g.players.get_mut(OTHER).unwrap().religion = Some(faiths[1]);
    set_pressure(&mut g, cities[0], &[(faiths[0], 10_000)]);
    set_pressure(&mut g, cities[1], &[(faiths[2], 10_000)]);
    g.systems.religion.inquisitions.insert(faiths[1]);
    (r, g, cities, faiths)
}
fn set_pressure(g: &mut Game, city: CityId, pressures: &[(ReligionId, i32)]) {
    let c = g.cities.get_mut(city).unwrap();
    c.religious_pressure = pressures.iter().copied().collect();
    religion::recompute_followers(c);
}
fn purchase(r: &Ruleset, g: &mut Game, city: CityId) -> UnitId {
    let cmd = Command::Purchase {
        city,
        kind: "inquisitor".into(),
    };
    let faith = g.players.get(OWNER).unwrap().faith.hundredths();
    let cost = religion::purchase_cost(r, g, city, "inquisitor").unwrap();
    assert!(religion::validate(r, g, OWNER, &cmd).is_ok());
    religion::apply(r, g, OWNER, cmd);
    assert_eq!(
        g.players.get(OWNER).unwrap().faith.hundredths(),
        faith - cost
    );
    let (id, unit) = g
        .units
        .iter()
        .find(|(_, u)| u.kind == "inquisitor")
        .unwrap();
    assert!(unit.movement.is_empty());
    // These removal fixtures start from the Inquisitor's next activation.
    g.units.get_mut(id).unwrap().movement =
        MovementPoints::from_whole(r.units["inquisitor"].movement);
    id
}
fn unit(
    r: &Ruleset,
    g: &mut Game,
    owner: PlayerId,
    kind: &str,
    plot: PlotId,
    faith: ReligionId,
) -> UnitId {
    let id = g.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        religion: Some(faith),
        charges: 3,
        religious_strength: 110,
        movement: MovementPoints::from_whole(r.units[kind].movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    g.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn remove(r: &Ruleset, g: &mut Game, u: UnitId, city: CityId) {
    let cmd = Command::RemoveHeresy { unit: u, city };
    let order = EngineCommand::System(SystemCommand::Religion(cmd.clone()));
    let sim = Simulator {
        rules: Arc::new(r.clone()),
        game: g.clone(),
    };
    assert!(
        sim.player_view()
            .unwrap()
            .religion_unit_options(u)
            .iter()
            .any(|family| family.choices.contains(&order))
    );
    assert!(religion::validate(r, g, OWNER, &cmd).is_ok());
    religion::apply(r, g, OWNER, cmd);
}
#[test]
fn purchase_full_removal_preserves_unit_faith_and_last_charge_lifecycle() {
    let (r, mut g, [city, _], f) = fixture();
    let u = purchase(&r, &mut g, city);
    assert_eq!(g.units.get(u).unwrap().charges, 4);
    assert_eq!(g.units.get(u).unwrap().religion, Some(f[0]));
    religion::unit_created(&r, &mut g, u, city);
    assert_eq!(
        g.units.get(u).unwrap().charges,
        4,
        "initialization is idempotent"
    );
    set_pressure(&mut g, city, &[(f[0], 1000), (f[1], 8000), (f[2], 500)]);
    g.systems
        .religion
        .fractional_pressure
        .insert(city, [(f[0], 23), (f[1], 99), (f[2], 75)].into());
    let neighbor = g.board.neighbors(g.cities.get(city).unwrap().plot)[1];
    let apostle = unit(&r, &mut g, OWNER, "apostle", neighbor, f[0]);
    religion::unit_created(&r, &mut g, apostle, city);
    let pending = g.systems.religion.promotion_choices.clone();
    assert!(!pending.is_empty());
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = sim.player_view().unwrap();
    assert_eq!(
        before.own_city_religious_pressure(city).unwrap()[&f[1]],
        8000
    );
    let g = &mut sim.game;
    let rng = g.rng.clone();
    let faith = g.players.get(OWNER).unwrap().faith.hundredths();
    remove(&sim.rules, g, u, city);
    let g = &sim.game;
    let c = g.cities.get(city).unwrap();
    assert_eq!(c.religious_pressure, [(f[0], 1150)].into());
    assert_eq!(religion::majority(c), Some(f[0]));
    assert!(!c.religion_followers.contains_key(&f[1]));
    assert!(!c.religion_followers.contains_key(&f[2]));
    assert_eq!(
        g.systems.religion.fractional_pressure[&city],
        [(f[0], 23)].into()
    );
    assert_eq!(
        sim.player_view().unwrap().own_city_religious_pressure(city),
        Some(&c.religious_pressure)
    );
    let g = &mut sim.game;
    assert_eq!(g.rng, rng);
    assert_eq!(g.systems.religion.promotion_choices, pending);
    assert_eq!(g.players.get(OWNER).unwrap().faith.hundredths(), faith);
    assert_eq!(g.units.get(u).unwrap().charges, 3);
    assert!(g.units.get(u).unwrap().movement.is_empty());
    for remaining in [2, 1, 0] {
        g.units.get_mut(u).unwrap().movement = MovementPoints::from_whole(4);
        remove(&sim.rules, g, u, city);
        if remaining > 0 {
            assert_eq!(g.units.get(u).unwrap().charges, remaining);
        }
    }
    assert!(!g.units.contains(u));
    assert!(!g.players.get(OWNER).unwrap().units.contains(&u));
    assert!(!g.systems.religion.initialized_units.contains(&u));
}
#[test]
fn removal_adds_unit_faith_to_an_unrepresented_city_and_upkeep_is_stable() {
    let (r, mut g, [city, other], f) = fixture();
    let u = purchase(&r, &mut g, city);
    set_pressure(&mut g, city, &[(f[1], 10000), (f[2], 5000)]);
    // No external religious source after removal: only secular growth is possible.
    set_pressure(&mut g, other, &[]);
    remove(&r, &mut g, u, city);
    assert_eq!(
        g.cities.get(city).unwrap().religious_pressure,
        [(f[0], 150)].into()
    );
    assert_eq!(
        g.cities.get(city).unwrap().religion_followers,
        [(f[0], 2)].into()
    );
    assert_eq!(religion::majority(g.cities.get(city).unwrap()), None);
    let json = serde_json::to_string(&g).unwrap();
    let mut replay: Game = serde_json::from_str(&json).unwrap();
    religion::on_round(&r, &mut g);
    religion::on_round(&r, &mut replay);
    assert_eq!(
        serde_json::to_string(&g).unwrap(),
        serde_json::to_string(&replay).unwrap()
    );
    assert_eq!(
        g.cities.get(city).unwrap().religious_pressure,
        [(f[0], 150)].into()
    );
}
#[test]
fn ordinary_control_and_removed_installed_trait_do_not_use_philip_name() {
    let (mut r, mut g, [city, _], f) = fixture();
    g.players.get_mut(OWNER).unwrap().leader = "philip_ii".into();
    r.leaders
        .get_mut("philip_ii")
        .unwrap()
        .abilities
        .retain(|a| !matches!(a, Ability::Rule(Trait::ElEscorial)));
    let u = purchase(&r, &mut g, city);
    assert_eq!(g.units.get(u).unwrap().charges, 3);
    g.units.get_mut(u).unwrap().hp = 63;
    set_pressure(&mut g, city, &[(f[0], 1000), (f[1], 8000), (f[2], 505)]);
    remove(&r, &mut g, u, city);
    assert_eq!(
        g.cities.get(city).unwrap().religious_pressure,
        [(f[0], 1113), (f[1], 2000), (f[2], 126)].into()
    );
    assert_eq!(
        g.cities.get(city).unwrap().religious_pressure_subunits,
        [(f[2], 64)].into()
    );
}
#[test]
fn ownership_visibility_range_and_charge_rejections_are_atomic() {
    let (r, mut g, [city, other], _) = fixture();
    let u = purchase(&r, &mut g, city);
    for case in 0..5 {
        let mut candidate = g.clone();
        let mut target = city;
        match case {
            0 => target = other,
            1 => {
                candidate
                    .players
                    .get_mut(OWNER)
                    .unwrap()
                    .visible
                    .remove(&candidate.cities.get(city).unwrap().plot);
            }
            2 => candidate.units.get_mut(u).unwrap().plot = PlotId(200),
            3 => candidate.units.get_mut(u).unwrap().charges = 0,
            _ => candidate.units.get_mut(u).unwrap().movement = MovementPoints::ZERO,
        }
        let cmd = Command::RemoveHeresy {
            unit: u,
            city: target,
        };
        let before = serde_json::to_string(&candidate).unwrap();
        assert!(religion::validate(&r, &candidate, OWNER, &cmd).is_err());
        religion::apply(&r, &mut candidate, OWNER, cmd);
        assert_eq!(before, serde_json::to_string(&candidate).unwrap());
    }
    // Captured cities use current ownership, not founder or old city index.
    g.cities.get_mut(other).unwrap().owner = OWNER;
    g.units.get_mut(u).unwrap().plot = g.cities.get(other).unwrap().plot;
    remove(&r, &mut g, u, other);
}
#[test]
fn military_and_theology_follow_current_empire_majorities_not_founder_or_unit_faith() {
    let (r, mut g, [a, b], f) = fixture();
    let from = g.cities.get(a).unwrap().plot;
    let to = g.cities.get(b).unwrap().plot;
    let attacker = unit(&r, &mut g, OWNER, "warrior", from, f[2]);
    let defender = unit(&r, &mut g, OTHER, "warrior", to, f[0]);
    // Both players founded the SAME faith, but now follow different faiths.
    let bonus =
        |g: &Game| civilization::complete::strength(&r, g, attacker, Some(defender), true, to);
    assert_eq!(bonus(&g), 5);
    assert_eq!(
        civilization::complete::strength(&r, &g, attacker, None, true, to),
        5,
        "hostile city target"
    );
    assert_eq!(
        civilization::complete::strength(&r, &g, attacker, Some(defender), false, from),
        5
    );
    assert_eq!(
        civilization::complete::religious_strength_bonus(
            &r,
            &g,
            g.units.get(attacker).unwrap(),
            Some(OTHER)
        ),
        5
    );
    for pressures in [vec![], vec![(f[0], 10000)]] {
        let mut same = g.clone();
        set_pressure(&mut same, b, &pressures);
        assert_eq!(bonus(&same), 0);
        assert_eq!(
            civilization::complete::religious_strength_bonus(
                &r,
                &same,
                same.units.get(attacker).unwrap(),
                Some(OTHER)
            ),
            0
        );
    }
    let mut no_own = g.clone();
    set_pressure(&mut no_own, a, &[]);
    assert_eq!(bonus(&no_own), 0);
    assert_eq!(religion::empire_majority(&g, OWNER), Some(f[0]));
    g.cities.get_mut(b).unwrap().owner = OWNER;
    g.players.get_mut(OWNER).unwrap().cities.push(b);
    g.players
        .get_mut(OTHER)
        .unwrap()
        .cities
        .retain(|id| *id != b);
    assert_eq!(
        religion::empire_majority(&g, OWNER),
        None,
        "one of two cities is only a tie"
    );
    assert_eq!(religion::empire_majority(&g, OTHER), None);
    assert_eq!(bonus(&g), 0);
}
#[test]
fn actual_military_and_theological_combat_consume_bonus_without_extra_rng() {
    for theological in [false, true] {
        let (r, mut g, [a, b], f) = fixture();
        let from = g.cities.get(a).unwrap().plot;
        let to = g.cities.get(b).unwrap().plot;
        // Military combat is outside city centers, on adjacent neutral plots.
        for plot in &mut g.board.plots {
            plot.city = None;
            plot.owner = None;
        }
        let attacker = unit(
            &r,
            &mut g,
            OWNER,
            if theological { "apostle" } else { "warrior" },
            from,
            f[2],
        );
        let defender = unit(
            &r,
            &mut g,
            OTHER,
            if theological { "apostle" } else { "warrior" },
            to,
            f[0],
        );
        g.diplomacy.relation_mut(OWNER, OTHER).at_war = true;
        let mut control_rules = r.clone();
        control_rules
            .leaders
            .get_mut("test_inquisitor")
            .unwrap()
            .abilities
            .retain(|a| !matches!(a, Ability::Rule(Trait::ElEscorial)));
        let mut control = g.clone();
        let rng = g.rng.clone();
        if theological {
            let cmd = Command::TheologicalCombat { attacker, defender };
            assert!(religion::validate(&r, &g, OWNER, &cmd).is_ok());
            religion::apply(&r, &mut g, OWNER, cmd.clone());
            religion::apply(&control_rules, &mut control, OWNER, cmd);
        } else {
            let cmd = EngineCommand::Attack {
                mode: r.units["warrior"].attack_modes[0],
                attacker,
                target: AttackTarget::Unit(defender),
            };
            let mut active = Simulator {
                rules: Arc::new(r),
                game: g,
            };
            let mut ordinary = Simulator {
                rules: Arc::new(control_rules),
                game: control,
            };
            active.execute(OWNER, cmd.clone()).unwrap();
            ordinary.execute(OWNER, cmd).unwrap();
            g = active.game;
            control = ordinary.game;
        }
        assert!(g.units.get(defender).unwrap().hp < control.units.get(defender).unwrap().hp);
        assert_eq!(g.rng, control.rng);
        assert_ne!(g.rng.gameplay, rng.gameplay);
        assert_eq!(g.rng.map, rng.map);
        assert_eq!(g.rng.policy, rng.policy);
    }
}

#[test]
fn grants_share_charge_factory_and_anarchy_does_not_disable_leader_trait() {
    let (r, mut g, [city, _], f) = fixture();
    g.players.get_mut(OWNER).unwrap().government_phase =
        c6_sim::government::GovernmentPhase::Anarchy {
            remaining_owner_settlements: 2,
        };
    g.systems
        .religion
        .pending_unit_grants
        .push(religion::PendingReligiousUnit {
            owner: OWNER,
            city,
            kind: "inquisitor".into(),
            count: 1,
            religion: Some(f[2]),
        });
    religion::on_round(&r, &mut g);
    let u = g
        .units
        .iter()
        .find(|(_, u)| u.kind == "inquisitor")
        .unwrap()
        .0;
    assert_eq!(g.units.get(u).unwrap().charges, 4);
    assert_eq!(
        g.units.get(u).unwrap().religion,
        Some(f[2]),
        "grant preserves captured faith"
    );
    assert!(g.systems.religion.pending_unit_grants.is_empty());
    assert_eq!(
        civilization::complete::religious_strength_bonus(
            &r,
            &g,
            g.units.get(u).unwrap(),
            Some(OTHER)
        ),
        5
    );
    set_pressure(&mut g, city, &[(f[0], 5000), (f[2], 1000)]);
    remove(&r, &mut g, u, city);
    assert_eq!(
        g.cities.get(city).unwrap().religious_pressure,
        [(f[2], 1150)].into()
    );
    assert_eq!(
        civilization::complete::religious_strength_bonus(
            &r,
            &g,
            g.units.get(u).unwrap(),
            Some(OTHER)
        ),
        0,
        "same majority faith after removal"
    );
}

#[test]
fn full_purge_survives_validated_simulator_snapshot_and_following_upkeep() {
    let r = stock_ruleset();
    let g = c6_sim::setup::new_game_with_roster(
        &r,
        GameConfig {
            major_players: 1,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            // Keep the solo match active after Spain founds its capital.
            victory_conditions: VictoryConditions::from_enabled(
                VictoryKind::ALL
                    .into_iter()
                    .filter(|&kind| kind != VictoryKind::Domination),
            ),
            ..Default::default()
        },
        &[civilization::CivilizationSelection {
            civilization: "spain".into(),
            leader: "philip_ii".into(),
        }],
    )
    .unwrap();
    let mut s = Simulator::new(Arc::new(r), g).unwrap();
    let cmd = s
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|c| matches!(c, EngineCommand::FoundCity { .. }))
        .unwrap();
    s.execute(OWNER, cmd).unwrap();
    let city = s.game.players.get(OWNER).unwrap().cities[0];
    let plot = s
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| s.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let site = s.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::HolySite,
        buildings: ["shrine".into(), "temple".into()].into(),
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(site);
    s.game.board.get_mut(plot).unwrap().district = Some(site);
    let own = s.game.world.religions.insert(Religion {
        founder: OWNER,
        name: "Own".into(),
        ..Default::default()
    });
    let rival = s.game.world.religions.insert(Religion {
        founder: OWNER,
        name: "Rival".into(),
        ..Default::default()
    });
    s.game.players.get_mut(OWNER).unwrap().religion = Some(own);
    s.game.players.get_mut(OWNER).unwrap().faith = 100_000.into();
    s.game.systems.religion.inquisitions.insert(own);
    set_pressure(&mut s.game, city, &[(own, 10000)]);
    let u = purchase(&s.rules, &mut s.game, city);
    set_pressure(&mut s.game, city, &[(own, 1000), (rival, 10000)]);
    remove(&s.rules, &mut s.game, u, city);
    assert_eq!(
        religion::majority(s.game.cities.get(city).unwrap()),
        Some(own)
    );
    let snapshot = s.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(resumed.snapshot_json().unwrap(), snapshot);
    religion::on_round(&s.rules, &mut s.game);
    religion::on_round(&resumed.rules, &mut resumed.game);
    assert_eq!(s.snapshot_json().unwrap(), resumed.snapshot_json().unwrap());
    assert!(
        !s.game
            .cities
            .get(city)
            .unwrap()
            .religious_pressure
            .contains_key(&rival)
    );
    assert_eq!(s.game.units.get(u).unwrap().charges, 3);
}
