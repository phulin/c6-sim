//! Public-reference gift selection regressions, not original-engine comparisons.
use c6_sim::{
    Command, MovementPoints as Mp, Simulator,
    content::stock_ruleset,
    culture::{self, Person, PersonLocation, Target},
    ids::{PlayerId, PlotId, UnitId},
    model::{Era, Terrain},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;
const A: PlayerId = PlayerId(0);

fn fixture(rules: Ruleset, norwegian: bool) -> Simulator {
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
    game.units = Default::default();
    game.systems.npc.villages.clear();
    game.systems.geography = Default::default();
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.technologies.clear();
        p.civics.clear();
        p.resources.clear();
        p.known_cliff_edges.clear();
        p.visible.extend(game.board.ids());
        p.discovered = (*p.visible).clone();
        p.era = Era::Ancient;
        p.civilization = "rome".into();
        p.leader = "trajan".into();
    }
    if norwegian {
        let p = game.players.get_mut(A).unwrap();
        p.civilization = "norway".into();
        p.leader = "harald_hardrada".into();
    }
    for tile in &mut game.board.plots {
        *tile = Default::default();
        tile.terrain = Terrain::Coast;
    }
    game.systems.culture.people.push(Person {
        definition: "hanno_the_navigator".into(),
        owner: A,
        charges: 1,
        location: PersonLocation::OnMap {
            embarked: false,
            plot: PlotId(0),
            movement: Mp::from_whole(4),
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    Simulator {
        rules: Arc::new(rules),
        game,
    }
}
fn command() -> Command {
    Command::System(SystemCommand::Culture(culture::Command::Activate {
        person: 0,
        target: Target::Plot(PlotId(0)),
    }))
}
fn grant(s: &mut Simulator, kind: &str, movement: i32) -> UnitId {
    let rng = serde_json::to_string(&s.game.rng).unwrap();
    s.execute(A, command()).unwrap();
    assert_eq!(serde_json::to_string(&s.game.rng).unwrap(), rng);
    let (id, u) = s.game.units.iter().next().unwrap();
    assert_eq!(u.kind, kind);
    assert_eq!(u.owner, A);
    assert_eq!(u.movement, Mp::from_whole(movement));
    assert_eq!(u.movement_start, Some(Mp::from_whole(movement)));
    assert_eq!(culture::unit_retirement_bonuses(&s.rules, &s.game, id).1, 2);
    assert!(s.game.players.get(A).unwrap().units.contains(&id));
    assert!(s.execute(A, command()).is_err());
    assert_eq!(s.game.units.len(), 1);
    id
}
#[test]
fn roman_and_norwegian_gifts_move_and_resume_without_regranting() {
    for (norwegian, key, allowance) in [(false, "galley", 5), (true, "viking_longship", 6)] {
        let mut s = fixture(stock_ruleset(), norwegian);
        let id = grant(&mut s, key, allowance);
        s.execute(
            A,
            Command::MoveUnit {
                unit: id,
                to: PlotId(1),
            },
        )
        .unwrap();
        assert_eq!(
            s.game.units.get(id).unwrap().movement,
            Mp::from_whole(allowance - 1)
        );
        let mut restored =
            Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
        for sim in [&mut s, &mut restored] {
            sim.execute(
                A,
                Command::MoveUnit {
                    unit: id,
                    to: PlotId(2),
                },
            )
            .unwrap();
            assert_eq!(
                sim.game.units.get(id).unwrap().movement,
                Mp::from_whole(allowance - 2)
            );
            assert_eq!(sim.game.units.len(), 1);
        }
        assert_eq!(
            s.snapshot_json().unwrap(),
            restored.snapshot_json().unwrap()
        );
    }
}
#[test]
fn installed_replacement_and_readiness_definitions_are_authoritative() {
    let mut rules = stock_ruleset();
    // Remove only the movement capability: no special-case Hanno immunity or key bonus.
    rules
        .units
        .get_mut("viking_longship")
        .unwrap()
        .start_movement_bonus = None;
    let mut s = fixture(rules, true);
    grant(&mut s, "viking_longship", 5);

    let mut rules = stock_ruleset();
    // A custom roster can assign the unique to Rome instead; selector follows it.
    let unique = rules.unique_content.get_mut("viking_longship").unwrap();
    unique.leader = None;
    unique.civilization = Some("rome".into());
    let mut roman = fixture(rules.clone(), false);
    grant(&mut roman, "viking_longship", 6);
    let mut norwegian = fixture(rules, true);
    grant(&mut norwegian, "galley", 5);
}
#[test]
fn era_progression_is_explicit_and_free_gifts_do_not_charge_resources_or_require_research() {
    let mut s = fixture(stock_ruleset(), false);
    s.game.players.get_mut(A).unwrap().era = Era::Industrial;
    let p = s.game.players.get(A).unwrap();
    assert!(p.technologies.is_empty());
    assert!(p.resources.is_empty());
    let gold = p.gold.cents();
    grant(&mut s, "ironclad", 7);
    let p = s.game.players.get(A).unwrap();
    assert!(p.technologies.is_empty());
    assert!(p.resources.is_empty());
    assert_eq!(p.gold.cents(), gold);
}
#[test]
fn custom_equal_era_selection_is_stable_and_unknown_fallback_is_rejected() {
    let mut rules = stock_ruleset();
    let mut unit = rules.units["galley"].clone();
    unit.movement = 7;
    rules.units.insert("zz_custom_galley".into(), unit);
    let mut s = fixture(rules.clone(), false);
    grant(&mut s, "zz_custom_galley", 9);

    // An era with no eligible candidate also rejects before retirement.
    for unit in rules.units.values_mut() {
        if unit.class == c6_sim::rules::UnitClass::NavalMelee {
            unit.era = Era::Future;
        }
    }
    let mut future = fixture(rules.clone(), false);
    let before = future.snapshot_json().unwrap();
    assert!(future.execute(A, command()).is_err());
    assert_eq!(future.snapshot_json().unwrap(), before);

    // All installed naval melee definitions are foreign uniques: no fabricated Galley.
    rules.units.retain(|key, unit| {
        unit.class != c6_sim::rules::UnitClass::NavalMelee || key == "viking_longship"
    });
    rules.units.get_mut("viking_longship").unwrap().era = Era::Ancient;
    let mut s = fixture(rules, false);
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(A, command()).is_err());
    assert_eq!(s.snapshot_json().unwrap(), before);
}
