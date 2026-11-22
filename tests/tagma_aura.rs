use c6_sim::{
    Command, MovementPoints, Simulator,
    content::stock_ruleset,
    engine::AttackTarget,
    ids::*,
    model::*,
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
    religion,
    rules::{Domain, Ruleset, UnitSupportAura},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    unit_auras::{Strength, strength_bonus},
};
use std::sync::Arc;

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
    g.systems.geography = Default::default();
    g.board.river_edges.clear();
    g.board.cliff_edges.clear();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.known_cliff_edges.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    for p in &mut g.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        p.hills = false;
        p.river = false;
        p.owner = None;
        p.city = None;
        p.district = None;
        p.improvement = None;
    }
    (r, g)
}
fn unit(g: &mut Game, owner: u32, kind: &str, plot: u32) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot: PlotId(plot),
        hp: 100,
        movement: MovementPoints::from_whole(4),
        attacks_remaining: 1,
        religious_strength: if kind == "apostle" { 110 } else { 0 },
        charges: 3,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}

#[test]
fn radius_domain_owner_nonstacking_and_installed_definition_authority() {
    let (mut r, mut g) = fixture();
    let recipient = unit(&mut g, 0, "warrior", 0);
    let source = unit(&mut g, 0, "tagma", 1);
    let bonus = |r: &Ruleset, g: &Game| strength_bonus(r, g, recipient, Strength::Combat);
    assert_eq!(bonus(&r, &g), 4);
    unit(&mut g, 0, "tagma", 1);
    assert_eq!(bonus(&r, &g), 4);
    for kind in ["galley", "fighter"] {
        g.units.get_mut(recipient).unwrap().kind = kind.into();
        assert_eq!(bonus(&r, &g), 0);
    }
    g.units.get_mut(recipient).unwrap().kind = "warrior".into();
    r.units.get_mut("tagma").unwrap().support_modifier = None;
    assert_eq!(bonus(&r, &g), 0);
    let mut custom = serde_json::to_value(&r.units["warrior"]).unwrap();
    assert!(custom.get("support_modifier").is_none());
    custom["support_aura"] = serde_json::json!({
        "range": 1,
        "recipient_domain": "Land",
        "combat_strength": 7,
        "religious_strength": 9
    });
    r.units.insert(
        "custom_source".into(),
        serde_json::from_value(custom).unwrap(),
    );
    g.units.get_mut(source).unwrap().kind = "custom_source".into();
    assert_eq!(bonus(&r, &g), 7);
    assert_eq!(strength_bonus(&r, &g, recipient, Strength::Religious), 9);
    g.units.get_mut(source).unwrap().owner = PlayerId(1);
    assert_eq!(bonus(&r, &g), 0);
    g.units.get_mut(source).unwrap().owner = PlayerId(0);
    g.units.get_mut(source).unwrap().plot = PlotId(5);
    assert_eq!(bonus(&r, &g), 0);
    g.units.get_mut(source).unwrap().plot = PlotId(0);
    assert_eq!(bonus(&r, &g), 7);
    assert!(Simulator::new(Arc::new(r), g).is_ok());
}

#[test]
fn wrapped_radius_and_strongest_source_are_evaluated_per_strength() {
    let (mut r, mut g) = fixture();
    g.board.wrap_x = true;
    let west = 0;
    let east = g.board.width - 1;
    let recipient = unit(&mut g, 0, "warrior", west);
    unit(&mut g, 0, "tagma", east);
    unit(&mut g, 0, "warrior", west + 1);
    r.units.get_mut("warrior").unwrap().support_aura = Some(UnitSupportAura {
        range: 1,
        recipient_domain: Domain::Land,
        combat_strength: 7,
        religious_strength: 3,
    });
    assert_eq!(strength_bonus(&r, &g, recipient, Strength::Combat), 7);
    assert_eq!(strength_bonus(&r, &g, recipient, Strength::Religious), 4);

    g.board.wrap_x = false;
    assert_eq!(strength_bonus(&r, &g, recipient, Strength::Combat), 7);
    assert_eq!(strength_bonus(&r, &g, recipient, Strength::Religious), 3);

    // Both formats may be installed on a single source. Its strongest value
    // in each channel still applies once.
    let mut modifier = r.units["tagma"].support_modifier.clone().unwrap();
    modifier.operations = vec![
        Operation::Add(Value::CombatStrength(2)),
        Operation::Add(Value::CombatStrength(3)),
        Operation::Add(Value::ReligiousStrength(8)),
    ];
    r.units.get_mut("warrior").unwrap().support_modifier = Some(modifier);
    assert_eq!(strength_bonus(&r, &g, recipient, Strength::Combat), 7);
    assert_eq!(strength_bonus(&r, &g, recipient, Strength::Religious), 8);
    r.units.get_mut("warrior").unwrap().support_aura = None;
    assert_eq!(strength_bonus(&r, &g, recipient, Strength::Combat), 5);
}

#[test]
fn self_exclusion_mutual_tagmas_colocated_apostles_and_query_purity() {
    let (r, mut g) = fixture();
    let first = unit(&mut g, 0, "tagma", 0);
    assert_eq!(strength_bonus(&r, &g, first, Strength::Combat), 0);
    let second = unit(&mut g, 0, "tagma", 1);
    assert_eq!(strength_bonus(&r, &g, first, Strength::Combat), 4);
    assert_eq!(strength_bonus(&r, &g, second, Strength::Combat), 4);
    let apostle = unit(&mut g, 0, "apostle", 0);
    g.board.get_mut(PlotId(0)).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: true,
    });
    let before = serde_json::to_string(&g).unwrap();
    for _ in 0..3 {
        assert_eq!(strength_bonus(&r, &g, apostle, Strength::Religious), 4);
    }
    assert_eq!(before, serde_json::to_string(&g).unwrap());
    let r = Arc::new(r);
    let sim = Simulator::new(r.clone(), g).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(r.clone(), &snapshot).unwrap();
    assert_eq!(
        strength_bonus(&r, &restored.game, apostle, Strength::Religious),
        4
    );
    let mut changed = (*r).clone();
    changed.units.get_mut("tagma").unwrap().support_modifier = None;
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &snapshot).is_err());
}

#[test]
fn checked_installation_rejects_unsupported_unit_support_rules() {
    let (mut rules, game) = fixture();
    let valid = rules.units["tagma"].support_modifier.clone().unwrap();
    let mut invalid = vec![Rule {
        recipient: RecipientKind::City,
        ..valid.clone()
    }];
    for operations in [
        vec![],
        vec![Operation::Add(Value::Food(1))],
        vec![Operation::AddPercent(Value::CombatStrength(4))],
    ] {
        invalid.push(Rule {
            operations,
            ..valid.clone()
        });
    }
    for condition in [
        RecipientCondition::SameOwner,
        RecipientCondition::OtherUnit,
        RecipientCondition::WithinRadius(1),
    ] {
        let mut rule = valid.clone();
        rule.conditions.retain(|c| *c != condition);
        invalid.push(rule);
    }
    let mut rule = valid;
    rule.conditions.push(RecipientCondition::SameCity);
    invalid.push(rule);
    for rule in invalid {
        rules.units.get_mut("tagma").unwrap().support_modifier = Some(rule);
        let error = Simulator::new(Arc::new(rules.clone()), game.clone())
            .err()
            .expect("unsupported unit support rule must be rejected");
        assert!(error.to_string().contains("unit support modifier"));
    }
}

#[test]
fn source_movement_recalculates_without_permanent_strength() {
    let (r, mut g) = fixture();
    let recipient = unit(&mut g, 0, "warrior", 0);
    let source = unit(&mut g, 0, "tagma", 1);
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    assert_eq!(
        strength_bonus(&sim.rules, &sim.game, recipient, Strength::Combat),
        4
    );
    sim.execute(
        PlayerId(0),
        Command::MoveUnit {
            unit: source,
            to: PlotId(2),
        },
    )
    .unwrap();
    assert_eq!(
        strength_bonus(&sim.rules, &sim.game, recipient, Strength::Combat),
        0
    );
    sim.execute(
        PlayerId(0),
        Command::MoveUnit {
            unit: source,
            to: PlotId(1),
        },
    )
    .unwrap();
    assert_eq!(
        strength_bonus(&sim.rules, &sim.game, recipient, Strength::Combat),
        4
    );
}

#[test]
fn attack_and_defense_receive_contextual_military_strength() {
    for supported_owner in [0, 1] {
        let (r, mut g) = fixture();
        g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
        let a = unit(&mut g, 0, "warrior", 0);
        let b = unit(&mut g, 1, "warrior", 1);
        // Source is one row away and adjacent to its intended recipient.
        let plot = g
            .board
            .neighbors(PlotId(supported_owner))
            .into_iter()
            .find(|p| *p != PlotId(0) && *p != PlotId(1))
            .unwrap();
        unit(&mut g, supported_owner, "tagma", plot.0);
        let mut plain = r.clone();
        plain.units.get_mut("tagma").unwrap().support_modifier = None;
        let mut boosted = Simulator::new(Arc::new(r), g.clone()).unwrap();
        let mut baseline = Simulator::new(Arc::new(plain), g).unwrap();
        let cmd = Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker: a,
            target: AttackTarget::Unit(b),
        };
        boosted.execute(PlayerId(0), cmd.clone()).unwrap();
        baseline.execute(PlayerId(0), cmd).unwrap();
        if supported_owner == 0 {
            assert!(boosted.game.units.get(b).unwrap().hp < baseline.game.units.get(b).unwrap().hp);
            assert!(boosted.game.units.get(a).unwrap().hp > baseline.game.units.get(a).unwrap().hp);
        } else {
            assert!(boosted.game.units.get(b).unwrap().hp > baseline.game.units.get(b).unwrap().hp);
            assert!(boosted.game.units.get(a).unwrap().hp < baseline.game.units.get(a).unwrap().hp);
        }
        assert_eq!(boosted.game.rng, baseline.game.rng);
    }
}

#[test]
fn theological_attacker_and_defender_use_same_aura_query_and_damage_formula() {
    for supported_owner in [0, 1] {
        let (r, mut g) = fixture();
        let a = unit(&mut g, 0, "apostle", 0);
        let b = unit(&mut g, 1, "apostle", 1);
        for (id, owner) in [(a, 0), (b, 1)] {
            let faith = g.world.religions.insert(Religion {
                founder: PlayerId(owner),
                name: format!("Faith {owner}"),
                ..Default::default()
            });
            g.units.get_mut(id).unwrap().religion = Some(faith);
        }
        unit(&mut g, supported_owner, "tagma", supported_owner);
        // Preserve existing Debater and injury terms while adding contextual support.
        g.units
            .get_mut(a)
            .unwrap()
            .promotions
            .insert("debater".into());
        g.units.get_mut(a).unwrap().hp = 90;
        let mut expected_rng = g.rng.clone();
        let roll = 24 + expected_rng.gameplay.below(13).unwrap();
        let counterroll = 24 + expected_rng.gameplay.below(13).unwrap();
        let mut plain = r.clone();
        plain.units.get_mut("tagma").unwrap().support_modifier = None;
        let mut boosted = Simulator::new(Arc::new(r), g.clone()).unwrap();
        let mut baseline = Simulator::new(Arc::new(plain), g).unwrap();
        let cmd = Command::System(SystemCommand::Religion(
            religion::Command::TheologicalCombat {
                attacker: a,
                defender: b,
            },
        ));
        boosted.execute(PlayerId(0), cmd.clone()).unwrap();
        baseline.execute(PlayerId(0), cmd).unwrap();
        let base_difference = 20 - 1;
        let support_difference = if supported_owner == 0 { 4 } else { -4 };
        for (game, difference) in [
            (&baseline.game, base_difference),
            (&boosted.game, base_difference + support_difference),
        ] {
            assert_eq!(
                game.units.get(b).unwrap().hp,
                100 - c6_sim::tactics::combat_damage(difference, roll)
            );
            assert_eq!(
                game.units.get(a).unwrap().hp,
                90 - c6_sim::tactics::combat_damage(-difference, counterroll)
            );
            assert_eq!(game.rng, expected_rng);
        }
    }
}
