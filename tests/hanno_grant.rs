//! Public-reference gift selection regressions, not original-engine comparisons.
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::UnitKind;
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
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        p.leader = Some(LeaderKind::Trajan);
    }
    if norwegian {
        let p = game.players.get_mut(A).unwrap();
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Norway));
        p.leader = Some(LeaderKind::HaraldHardrada);
    }
    for tile in &mut game.board.plots {
        *tile = Default::default();
        tile.terrain = Terrain::Coast;
    }
    game.systems.culture.people.push(Person {
        definition: c6_sim::culture::PersonDefId::HannoTheNavigator,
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
fn grant(s: &mut Simulator, kind: UnitKind, movement: i32) -> UnitId {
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
fn installed_replacement_and_readiness_definitions_are_authoritative() {
    let mut rules = stock_ruleset();
    // Remove only the movement capability: no special-case Hanno immunity or key bonus.
    rules
        .units
        .get_mut(UnitKind::VikingLongship)
        .unwrap()
        .start_movement_bonus = None;
    let mut s = fixture(rules, true);
    grant(&mut s, UnitKind::VikingLongship, 5);

    let mut rules = stock_ruleset();
    // A custom roster can assign the unique to Rome instead; selector follows it.
    let unique = rules
        .unique_content
        .items
        .get_mut(UnitKind::VikingLongship)
        .unwrap();
    unique.leader = None;
    unique.civilization = Some(CivilizationKind::Rome);
    let mut roman = fixture(rules.clone(), false);
    grant(&mut roman, UnitKind::VikingLongship, 6);
    let mut norwegian = fixture(rules, true);
    grant(&mut norwegian, UnitKind::Galley, 5);
}
#[test]
fn era_progression_is_explicit_and_free_gifts_do_not_charge_resources_or_require_research() {
    let mut s = fixture(stock_ruleset(), false);
    s.game.players.get_mut(A).unwrap().era = Era::Industrial;
    let p = s.game.players.get(A).unwrap();
    assert!(p.technologies.is_empty());
    assert!(p.resources.is_empty());
    let gold = p.gold.cents();
    grant(&mut s, UnitKind::Ironclad, 7);
    let p = s.game.players.get(A).unwrap();
    assert!(p.technologies.is_empty());
    assert!(p.resources.is_empty());
    assert_eq!(p.gold.cents(), gold);
}
#[test]
fn custom_equal_era_selection_is_stable_and_unknown_fallback_is_rejected() {
    let mut rules = stock_ruleset();
    let mut unit = rules.units[UnitKind::Galley].clone();
    unit.movement = 7;
    rules.units.insert(UnitKind::Trebuchet, unit);
    let mut s = fixture(rules.clone(), false);
    grant(&mut s, UnitKind::Trebuchet, 9);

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
        unit.class != c6_sim::rules::UnitClass::NavalMelee || key == UnitKind::VikingLongship
    });
    rules.units.get_mut(UnitKind::VikingLongship).unwrap().era = Era::Ancient;
    let mut s = fixture(rules, false);
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(A, command()).is_err());
    assert_eq!(s.snapshot_json().unwrap(), before);
}
