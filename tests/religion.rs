use c6_sim::{
    content::stock_ruleset,
    ids::*,
    model::*,
    religion::{self, Command},
    setup::{GameConfig, new_game},
};
fn fixture() -> (c6_sim::rules::Ruleset, Game, CityId, CityId) {
    let mut r = stock_ruleset();
    religion::install_rules(&mut r);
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
    let a = g.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(10),
        population: 4,
        ..Default::default()
    });
    let b = g.cities.insert(City {
        owner: PlayerId(1),
        founder: PlayerId(1),
        plot: PlotId(11),
        population: 4,
        ..Default::default()
    });
    for (p, c) in [(PlayerId(0), a), (PlayerId(1), b)] {
        g.players.get_mut(p).unwrap().cities.push(c);
        g.players.get_mut(p).unwrap().faith = 100000;
        g.players
            .get_mut(p)
            .unwrap()
            .visible
            .extend([PlotId(10), PlotId(11)]);
        let d = g.districts.insert(District {
            city: c,
            kind: "holy_site".into(),
            plot: g.cities.get(c).unwrap().plot,
            buildings: ["shrine".into(), "temple".into()].into(),
            ..Default::default()
        });
        g.cities.get_mut(c).unwrap().districts.push(d);
    }
    (r, g, a, b)
}
fn add_unit(
    g: &mut Game,
    owner: PlayerId,
    plot: PlotId,
    kind: &str,
    religion: Option<ReligionId>,
    charges: u32,
) -> UnitId {
    let id = g.units.insert(Unit {
        owner,
        plot,
        kind: kind.into(),
        religion,
        charges,
        hp: 100,
        movement: 4,
        attacks_remaining: 1,
        religious_strength: 110,
        ..Default::default()
    });
    g.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn found(r: &c6_sim::rules::Ruleset, g: &mut Game, city: CityId) -> ReligionId {
    religion::apply(
        r,
        g,
        PlayerId(0),
        Command::SelectPantheon {
            belief: "god_of_the_sea".into(),
        },
    );
    let prophet = add_unit(
        g,
        PlayerId(0),
        g.cities.get(city).unwrap().plot,
        "great_prophet",
        None,
        0,
    );
    let cmd = Command::Found {
        prophet,
        city,
        name: "Chosen Faith".into(),
        founder: "tithe".into(),
        follower: "choral_music".into(),
    };
    assert!(religion::validate(r, g, PlayerId(0), &cmd).is_ok());
    religion::apply(r, g, PlayerId(0), cmd);
    g.players.get(PlayerId(0)).unwrap().religion.unwrap()
}
#[test]
fn choices_are_explicit_unique_and_faith_is_spent() {
    let (r, mut g, a, _) = fixture();
    let before = g.players.get(PlayerId(0)).unwrap().faith;
    let id = found(&r, &mut g, a);
    assert_eq!(g.players.get(PlayerId(0)).unwrap().faith, before - 2500);
    assert_eq!(g.world.religions.get(id).unwrap().beliefs.len(), 3);
    assert!(
        religion::validate(
            &r,
            &g,
            PlayerId(1),
            &Command::SelectPantheon {
                belief: "god_of_the_sea".into()
            }
        )
        .is_err()
    );
    assert_eq!(g.world.religions.get(id).unwrap().holy_city, Some(a));
    assert_eq!(religion::majority(g.cities.get(a).unwrap()), Some(id));
}
#[test]
fn spread_consumes_last_charge_and_hides_unknown_targets() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    let u = add_unit(
        &mut g,
        PlayerId(0),
        PlotId(10),
        "missionary",
        Some(faith),
        1,
    );
    let cmd = Command::Spread { unit: u, city: b };
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&PlotId(11));
    assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_err());
    assert!(!religion::legal_commands(&r, &g, PlayerId(0)).contains(&cmd));
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .insert(PlotId(11));
    religion::apply(&r, &mut g, PlayerId(0), cmd);
    assert!(!g.units.contains(u));
    assert!(!g.players.get(PlayerId(0)).unwrap().units.contains(&u));
    assert!(g.cities.get(b).unwrap().religion_followers[&faith] >= 2);
}
#[test]
fn apostle_decision_does_not_auto_select_and_unlocks_inquisition() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let u = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    assert!(
        religion::legal_commands(&r, &g, PlayerId(0))
            .iter()
            .any(|c| matches!(c, Command::Evangelize { .. }))
    );
    assert_eq!(g.world.religions.get(faith).unwrap().beliefs.len(), 3);
    religion::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::LaunchInquisition { apostle: u },
    );
    assert!(g.systems.religion.inquisitions.contains(&faith));
    assert!(!g.units.contains(u));
    assert!(religion::purchase_allowed(&r, &g, PlayerId(0), a, "inquisitor").is_ok());
}
#[test]
fn theology_at_peace_uses_only_gameplay_rng_and_replays() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let other = g.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Other".into(),
        ..Default::default()
    });
    let attacker = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    let defender = add_unit(
        &mut g,
        PlayerId(1),
        PlotId(11),
        "missionary",
        Some(other),
        3,
    );
    g.units.get_mut(defender).unwrap().hp = 1;
    let cmd = Command::TheologicalCombat { attacker, defender };
    assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_ok());
    let old = g.rng.clone();
    let mut replay = g.clone();
    religion::apply(&r, &mut g, PlayerId(0), cmd.clone());
    religion::apply(&r, &mut replay, PlayerId(0), cmd);
    assert_ne!(old.gameplay, g.rng.gameplay);
    assert_eq!(old.map, g.rng.map);
    assert_eq!(old.policy, g.rng.policy);
    assert_eq!(
        serde_json::to_string(&g).unwrap(),
        serde_json::to_string(&replay).unwrap()
    );
    assert!(!g.units.contains(defender));
}
#[test]
fn conversion_persists_across_capture_growth_and_drives_victory() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    g.cities
        .get_mut(b)
        .unwrap()
        .religious_pressure
        .insert(faith, 2000);
    religion::on_round(&r, &mut g);
    assert!(
        c6_sim::systems::victories(&g)
            .iter()
            .any(|v| v.kind == VictoryKind::Religion)
    );
    let c = g.cities.get_mut(b).unwrap();
    c.owner = PlayerId(0);
    c.population = 7;
    religion::recompute_followers(c);
    assert_eq!(religion::majority(c), Some(faith));
    assert!(c.religion_followers.values().sum::<u32>() <= 7);
}
#[test]
fn purchased_units_use_local_faith_and_beliefs_not_owner_faith() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    g.cities
        .get_mut(b)
        .unwrap()
        .religious_pressure
        .insert(faith, 2000);
    religion::recompute_followers(g.cities.get_mut(b).unwrap());
    let before = g.players.get(PlayerId(1)).unwrap().faith;
    let cmd = Command::Purchase {
        city: b,
        kind: "missionary".into(),
    };
    assert!(religion::validate(&r, &g, PlayerId(1), &cmd).is_ok());
    religion::apply(&r, &mut g, PlayerId(1), cmd);
    assert_eq!(g.players.get(PlayerId(1)).unwrap().faith, before - 15000);
    assert!(g.units.iter().any(|(_, u)| u.owner == PlayerId(1)
        && u.kind == "missionary"
        && u.religion == Some(faith)));
    assert_eq!(religion::city_yields(&r, &g, b).culture, 600);
}
#[test]
fn invalid_command_is_atomic_and_enumeration_is_pure() {
    let (r, mut g, a, b) = fixture();
    let _ = found(&r, &mut g, a);
    let before = serde_json::to_string(&g).unwrap();
    let _ = religion::legal_commands(&r, &g, PlayerId(0));
    religion::apply(
        &r,
        &mut g,
        PlayerId(1),
        Command::RemoveHeresy {
            unit: UnitId(99999),
            city: b,
        },
    );
    assert_eq!(before, serde_json::to_string(&g).unwrap());
}
#[test]
fn pantheon_plot_effects_and_unsupported_roster_are_explicit() {
    let (r, mut g, _, _) = fixture();
    religion::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::SelectPantheon {
            belief: "god_of_craftsmen".into(),
        },
    );
    let p = g.board.get_mut(PlotId(10)).unwrap();
    p.resource = Some("iron".into());
    p.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    let y = religion::plot_yields(&r, &g, PlayerId(0), PlotId(10));
    assert_eq!(y.faith, 100);
    assert_eq!(y.production, 100);
    assert!(
        religion::unsupported_beliefs()
            .iter()
            .any(|b| b.key == "warrior_monks")
    );
    assert!(
        religion::validate(
            &r,
            &g,
            PlayerId(1),
            &Command::SelectPantheon {
                belief: "fertility_rites".into()
            }
        )
        .is_err()
    );
}
#[test]
fn founder_benefits_and_worship_category_are_exclusive() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let apostle = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    religion::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::Evangelize {
            apostle,
            belief: "mosque".into(),
        },
    );
    let second = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    assert!(
        religion::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Evangelize {
                apostle: second,
                belief: "wat".into()
            }
        )
        .is_err()
    );
    let before = g.players.get(PlayerId(0)).unwrap().gold;
    religion::on_player_turn(&r, &mut g, PlayerId(0));
    assert!(g.players.get(PlayerId(0)).unwrap().gold > before);
    assert!(!religion::worship_building_allowed(&g, a, "wat"));
    assert!(religion::worship_building_allowed(&g, a, "mosque"));
}
