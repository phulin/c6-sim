//! Public-rules regressions for the approximate GS El Escorial profile.
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::LeaderKind;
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
    let philip = r.leaders[LeaderKind::PhilipIi].clone();
    r.leaders.insert(LeaderKind::Trajan, philip);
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
        p.civilization = None;
        p.leader = None;
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
        p.faith = 1_000_000.into();
    }
    g.players.get_mut(OWNER).unwrap().leader = Some(LeaderKind::Trajan);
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
            buildings: [BuildingKind::Shrine, BuildingKind::Temple].into(),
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
        kind: UnitKind::Inquisitor,
    };
    let faith = g.players.get(OWNER).unwrap().faith.hundredths();
    let cost = religion::purchase_cost(r, g, city, UnitKind::Inquisitor).unwrap();
    assert!(religion::validate(r, g, OWNER, &cmd).is_ok());
    religion::apply(r, g, OWNER, cmd);
    assert_eq!(
        g.players.get(OWNER).unwrap().faith.hundredths(),
        faith - cost
    );
    let (id, unit) = g
        .units
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Inquisitor)
        .unwrap();
    assert!(unit.movement.is_empty());
    // These removal fixtures start from the Inquisitor's next activation.
    g.units.get_mut(id).unwrap().movement =
        MovementPoints::from_whole(r.units[UnitKind::Inquisitor].movement);
    id
}
fn unit(
    r: &Ruleset,
    g: &mut Game,
    owner: PlayerId,
    kind: UnitKind,
    plot: PlotId,
    faith: ReligionId,
) -> UnitId {
    let id = g.units.insert(Unit {
        owner,
        kind,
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
            if theological {
                UnitKind::Apostle
            } else {
                UnitKind::Warrior
            },
            from,
            f[2],
        );
        let defender = unit(
            &r,
            &mut g,
            OTHER,
            if theological {
                UnitKind::Apostle
            } else {
                UnitKind::Warrior
            },
            to,
            f[0],
        );
        g.diplomacy.relation_mut(OWNER, OTHER).at_war = true;
        let mut control_rules = r.clone();
        control_rules
            .leaders
            .get_mut(LeaderKind::Trajan)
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
                mode: r.units[UnitKind::Warrior].attack_modes[0],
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
            kind: UnitKind::Inquisitor,
            count: 1,
            religion: Some(f[2]),
        });
    religion::on_round(&r, &mut g);
    let u = g
        .units
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Inquisitor)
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
