use super::*;
use crate::model::PolicyKind;
use crate::research::{membership::CivicId, membership::TechnologyId};
use crate::{
    diplomacy::{Denouncement, directed_key},
    hex::Board,
    model::{City, Player, Plot, Unit},
    setup::{GameConfig, new_game},
};

const MAJOR: PlayerId = PlayerId(0);
const OTHER_MAJOR: PlayerId = PlayerId(1);
const CENTER: PlotId = PlotId(0);

struct Fixture {
    rules: Ruleset,
    game: Game,
    owner: PlayerId,
    city: CityId,
}

impl Fixture {
    fn new() -> Self {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(10, 1, false, Plot::default());
        game.units = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
        }
        let owner = game.players.insert(Player {
            kind: PlayerKind::CityState,
            alive: true,
            ..Player::default()
        });
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot: CENTER,
            hp: 200,
            ..City::default()
        });
        game.systems.tactics.strongest_melee.insert(owner, 25);
        Self {
            rules,
            game,
            owner,
            city,
        }
    }

    fn war(&mut self, opponent: PlayerId) {
        self.game
            .diplomacy
            .relation_mut(self.owner, opponent)
            .at_war = true;
    }

    fn threatened<const N: usize>(&self, sightings: [TargetsUnitSighting<'_>; N]) -> bool {
        self.facts(sightings).threatened
    }

    fn facts<const N: usize>(&self, sightings: [TargetsUnitSighting<'_>; N]) -> ThreatFacts {
        evaluate(&self.rules, &self.game, self.city, sightings)
    }

    fn add_warrior(&mut self, owner: PlayerId, plot: PlotId) -> crate::ids::UnitId {
        let warrior = self.game.units.insert(Unit {
            owner,
            kind: UnitKind::Warrior,
            plot,
            hp: 100,
            ..Unit::default()
        });
        self.game
            .players
            .get_mut(owner)
            .unwrap()
            .units
            .push(warrior);
        warrior
    }
}

fn seen(owner: PlayerId, kind: &UnitKind, distance: u32, age: u8) -> TargetsUnitSighting<'_> {
    TargetsUnitSighting {
        owner,
        kind,
        plot: PlotId(distance),
        hp: 100,
        formation: 1,
        age,
    }
}

#[test]
fn full_city_center_skips_only_its_assault_opponent_at_distance_five() {
    use crate::npc::{
        city_state_assault::{AssaultSite, register, retarget_or_retire},
        city_state_assault_evaluation::{AssaultCandidate, AssaultDefinition},
        city_state_defense,
    };

    let mut f = Fixture::new();
    f.game.board.get_mut(CENTER).unwrap().city = Some(f.city);
    f.game.players.get_mut(f.owner).unwrap().cities.push(f.city);
    let [near_target, far_target] = [PlotId(5), PlotId(6)].map(|plot| {
        let city = f.game.cities.insert(City {
            owner: MAJOR,
            plot,
            ..City::default()
        });
        f.game.board.get_mut(plot).unwrap().city = Some(city);
        AssaultSite { city, plot }
    });

    let warrior = UnitKind::Warrior.into();
    let close = seen(MAJOR, &warrior, 1, 0);
    let other = seen(OTHER_MAJOR, &warrior, 1, 0);
    f.war(MAJOR);
    f.war(OTHER_MAJOR);
    f.game.systems.npc.city_state_threats.publish(
        f.city,
        ThreatFacts {
            threatened: true,
            extra_close_units: true,
        },
    );
    city_state_defense::start_from_city_build(&f.rules, &mut f.game, f.owner);
    assert!(city_state_defense::has_active_operation(&f.game, f.owner));
    assert!(f.threatened([close]));

    assert!(register(
        &mut f.game,
        f.owner,
        AssaultCandidate {
            definition: AssaultDefinition::AttackEnemyCity,
            enemy: MAJOR,
            target_city: near_target.city,
            target_plot: near_target.plot,
            rally_city: f.city,
            rally_plot: CENTER,
            odds: 1.0,
            score_q8: 256,
            capture_value_q8: 256,
        }
    ));
    assert_eq!(f.facts([close; 3]), ThreatFacts::default());
    assert_eq!(
        f.facts([close, close, close, other]),
        ThreatFacts {
            threatened: true,
            extra_close_units: false,
        }
    );

    f.game.cities.get_mut(f.city).unwrap().hp -= 1;
    assert!(f.threatened([close]));
    f.game.cities.get_mut(f.city).unwrap().hp += 1;
    assert!(retarget_or_retire(&mut f.game, f.owner, Some(far_target)));
    assert!(f.threatened([close]));

    assert!(retarget_or_retire(&mut f.game, f.owner, Some(near_target)));
    crate::diplomacy::peace_after_liberation(&mut f.game, f.owner, MAJOR);
    assert!(
        f.game
            .systems
            .npc
            .city_state_assaults
            .active(f.owner)
            .is_none()
    );
    assert!(f.threatened([close; 3]));
}

#[test]
fn peace_war_friendship_and_denouncements_set_the_opponent_threshold() {
    let mut f = Fixture::new();
    let warrior = UnitKind::Warrior.into();
    let nearby = || seen(MAJOR, &warrior, 3, 0);
    assert!(!f.threatened([nearby()]));
    assert!(f.threatened([nearby(), nearby()]));
    assert!(!f.threatened([nearby(), seen(OTHER_MAJOR, &warrior, 3, 0)]));

    for (from, to) in [(MAJOR, f.owner), (f.owner, MAJOR)] {
        let key = directed_key(from, to);
        let since = f.game.turn;
        f.game.systems.diplomacy.denouncements.insert(
            key,
            Denouncement {
                by: from,
                since,
                until: since + 1,
            },
        );
        assert!(f.threatened([nearby()]));
        f.game.turn += 1;
        assert!(!f.threatened([nearby()]));
        f.game.systems.diplomacy.denouncements.remove(&key);
    }
    f.war(MAJOR);
    assert!(f.threatened([nearby()]));
    f.game.diplomacy.relation_mut(f.owner, MAJOR).friendship = true;
    assert!(!f.threatened([nearby(), nearby()]));
}

#[test]
fn target_age_and_player_kind_limit_remembered_plots() {
    let mut f = Fixture::new();
    f.war(MAJOR);
    let warrior = UnitKind::Warrior.into();
    assert!(f.threatened([seen(MAJOR, &warrior, 5, 2)]));
    assert!(!f.threatened([seen(MAJOR, &warrior, 6, 2)]));
    assert!(!f.threatened([seen(MAJOR, &warrior, 5, 3)]));

    let free_cities = f.game.players.insert(Player {
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Player::default()
    });
    assert!(!f.threatened([seen(free_cities, &warrior, 3, 0)]));
    f.war(free_cities);
    assert!(f.threatened([seen(free_cities, &warrior, 3, 2)]));
    assert!(!f.threatened([seen(free_cities, &warrior, 4, 2)]));
    f.game.players.get_mut(free_cities).unwrap().alive = false;
    assert!(!f.threatened([seen(free_cities, &warrior, 3, 0)]));
}

#[test]
fn barbarians_except_anti_cavalry_are_threats_without_recorded_war() {
    let mut f = Fixture::new();
    let barbarians = f.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        ..Player::default()
    });
    let warrior = UnitKind::Warrior.into();
    let spearman = UnitKind::Spearman.into();
    let missionary = UnitKind::Missionary.into();
    assert!(f.threatened([seen(barbarians, &warrior, 3, 0)]));
    assert!(!f.threatened([seen(barbarians, &spearman, 3, 0)]));
    let close_defender = seen(barbarians, &spearman, 2, 0);
    assert_eq!(
        f.facts([close_defender; 3]),
        ThreatFacts {
            threatened: false,
            extra_close_units: true,
        }
    );
    assert_eq!(
        f.facts([
            close_defender,
            close_defender,
            close_defender,
            seen(barbarians, &warrior, 3, 0),
        ]),
        ThreatFacts {
            threatened: true,
            extra_close_units: true,
        }
    );
    f.war(MAJOR);
    assert!(f.threatened([seen(MAJOR, &spearman, 3, 0)]));
    assert!(!f.threatened([seen(MAJOR, &missionary, 1, 0)]));
}

#[test]
fn three_close_scouts_threaten_a_city_at_war() {
    let mut f = Fixture::new();
    f.game.systems.tactics.strongest_melee.insert(f.owner, 60);
    let scout = UnitKind::Scout.into();
    let nearby = || seen(MAJOR, &scout, 2, 2);
    assert_eq!(
        f.facts([nearby(), nearby(), nearby()]),
        ThreatFacts {
            threatened: false,
            extra_close_units: true,
        }
    );
    f.war(MAJOR);
    assert!(!f.threatened([nearby(), nearby()]));
    assert!(!f.threatened([nearby(), nearby(), seen(MAJOR, &scout, 3, 2)]));
    assert!(f.threatened([nearby(), nearby(), nearby()]));
}

#[test]
fn close_count_is_shared_only_by_eligible_opponents_examined_before_return() {
    let mut f = Fixture::new();
    let scout = UnitKind::Scout.into();
    let warrior = UnitKind::Warrior.into();
    let peaceful = seen(MAJOR, &scout, 2, 2);
    let wartime = seen(OTHER_MAJOR, &scout, 4, 0);
    f.war(OTHER_MAJOR);
    assert_eq!(
        f.facts([wartime, peaceful, peaceful, peaceful]),
        ThreatFacts {
            threatened: true,
            extra_close_units: true,
        }
    );
    f.game.diplomacy.relation_mut(f.owner, MAJOR).friendship = true;
    assert_eq!(
        f.facts([wartime, peaceful, peaceful, peaceful]),
        ThreatFacts::default()
    );

    f.game.diplomacy.relation_mut(f.owner, MAJOR).friendship = false;
    f.war(MAJOR);
    let earlier_threat = seen(MAJOR, &warrior, 4, 0);
    let later_group = seen(OTHER_MAJOR, &scout, 2, 0);
    assert_eq!(
        f.facts([later_group, later_group, later_group, earlier_threat]),
        ThreatFacts {
            threatened: true,
            extra_close_units: false,
        }
    );
}

#[test]
fn legacy_threat_snapshots_keep_plain_threat_and_use_live_inner_damage() {
    let mut f = Fixture::new();
    let legacy = serde_json::to_string(&BTreeMap::from([(f.city, true)])).unwrap();
    let mut threats: CityStateThreats = serde_json::from_str(&legacy).unwrap();
    let defensive = |threats: &CityStateThreats, f: &Fixture| {
        threats.defensive_builds_only(&f.rules, &f.game, f.city)
    };
    assert_eq!(threats.published(f.city), Some(true));
    f.game.cities.get_mut(f.city).unwrap().outer_defense.damage = 30;
    assert!(!defensive(&threats, &f));
    f.game.cities.get_mut(f.city).unwrap().hp -= 1;
    assert!(defensive(&threats, &f));
    f.game.cities.get_mut(f.city).unwrap().hp += 1;

    threats.publish(
        f.city,
        ThreatFacts {
            threatened: true,
            extra_close_units: true,
        },
    );
    let saved = serde_json::to_string(&threats).unwrap();
    let loaded = serde_json::from_str(&saved).unwrap();
    assert!(defensive(&loaded, &f));
}

#[test]
fn broad_army_gate_sums_signed_wound_adjustments_and_formation_bonuses() {
    let mut f = Fixture::new();
    f.war(MAJOR);
    f.game.systems.tactics.strongest_melee.insert(f.owner, 60);
    let mut weak_scout = f.rules.units[UnitKind::Scout].clone();
    weak_scout.melee = 5;
    f.rules.units.insert(UnitKind::Scout, weak_scout);
    let scout = UnitKind::Scout.into();
    let wounded = TargetsUnitSighting {
        hp: 10,
        ..seen(MAJOR, &scout, 2, 0)
    };
    let corps = TargetsUnitSighting {
        formation: 2,
        ..wounded
    };
    let army = TargetsUnitSighting {
        formation: 3,
        ..wounded
    };
    assert!(!f.threatened([corps, wounded, wounded]));
    assert!(f.threatened([army, wounded, wounded]));
}

#[test]
fn ranged_and_bombard_strength_use_distinct_eligibility_rules() {
    let mut f = Fixture::new();
    f.war(MAJOR);
    f.game.systems.tactics.strongest_melee.insert(f.owner, 50);
    let archer = UnitKind::Archer.into();
    let warrior = UnitKind::Warrior.into();
    let catapult = UnitKind::Catapult.into();
    // At 40 city defense a ranged strength of 25 exactly meets the exclusion boundary.
    let ranged = || seen(MAJOR, &archer, 3, 0);
    assert!(!f.threatened([ranged(), ranged(), ranged()]));
    f.game.systems.tactics.strongest_melee.insert(f.owner, 49);
    assert!(f.threatened([ranged(), ranged()]));
    assert!(!f.threatened([seen(MAJOR, &warrior, 3, 0); 3]));
    assert!(f.threatened([seen(MAJOR, &catapult, 3, 0)]));
}

#[test]
fn garrison_and_largest_envoy_count_raise_defense_independently() {
    let mut f = Fixture::new();
    let defense = |f: &Fixture| city_defense_for_threat(&f.rules, &f.game, f.city).unwrap();
    assert_eq!(defense(&f).without_garrison, 15);
    f.game
        .players
        .get_mut(MAJOR)
        .unwrap()
        .envoys
        .insert(f.owner, 4);
    f.game
        .players
        .get_mut(OTHER_MAJOR)
        .unwrap()
        .envoys
        .insert(f.owner, 2);
    assert_eq!(defense(&f).without_garrison, 19);
    let defender = f.game.units.insert(Unit {
        owner: f.owner,
        kind: UnitKind::Warrior,
        plot: CENTER,
        hp: 93,
        ..Unit::default()
    });
    f.game
        .systems
        .tactics
        .units
        .entry(defender)
        .or_default()
        .formation = 3;
    let result = defense(&f);
    assert_eq!(result.without_garrison, 19);
    assert!(result.modifiers_with_garrison > CombatStrength::from(25));
    assert!(result.modifiers_with_garrison < CombatStrength::from(26));
    let warrior = UnitKind::Warrior.into();
    let nearby = || seen(MAJOR, &warrior, 3, 0);
    assert!(!f.threatened([nearby(), nearby()]));
    f.game.units.get_mut(defender).unwrap().hp = 20;
    assert!(f.threatened([nearby(), nearby()]));
}

#[test]
fn outer_strength_modifier_applies_to_steel_defenses_while_they_have_hp() {
    let mut f = Fixture::new();
    let owner = f.game.players.get_mut(f.owner).unwrap();
    owner.civics.insert(CivicId::DefensiveTactics);
    owner.policies.insert(PolicyKind::Bastions);
    owner.technologies.insert(TechnologyId::Steel);
    let defense = |f: &Fixture| city_defense_for_threat(&f.rules, &f.game, f.city).unwrap();
    assert_eq!(defense(&f).without_garrison, 21);
    assert_eq!(defense(&f).modifiers_with_garrison, CombatStrength::from(6));
    let capacity = crate::fortifications::capacity(&f.rules, &f.game, f.city);
    f.game.cities.get_mut(f.city).unwrap().outer_defense.damage = capacity;
    assert_eq!(defense(&f).without_garrison, 15);
    assert_eq!(defense(&f).modifiers_with_garrison, CombatStrength::from(0));
}

#[test]
fn previous_city_build_result_survives_a_game_save_until_publication() {
    use crate::npc::opening_combat;

    let mut f = Fixture::new();
    f.game.world.difficulty = Some(crate::setup::DifficultySettings {
        level: crate::setup::GameDifficulty::Prince,
        human_player: MAJOR,
    });
    f.war(MAJOR);
    f.game.systems.tactics.strongest_melee.insert(f.owner, 20);
    f.game.active_player = f.owner;
    f.game.systems.npc.opening_combat = Some(Default::default());
    let owner = f.game.players.get_mut(f.owner).unwrap();
    owner.capital = Some(f.city);
    owner.cities.push(f.city);
    f.add_warrior(f.owner, CENTER);
    let enemy = f.add_warrior(MAJOR, PlotId(1));
    let city = f.city;
    let scan = |f: &mut Fixture| {
        crate::visibility::refresh_visibility(&f.rules, &mut f.game);
        opening_combat::begin_activation(&f.rules, &mut f.game, f.owner);
        opening_combat::freeze_city_build(&f.rules, &mut f.game, f.owner);
        opening_combat::scan_for_city_build(&f.rules, &mut f.game);
    };
    scan(&mut f);
    assert!(
        f.game
            .systems
            .entity_knowledge
            .for_player(f.owner)
            .and_then(|knowledge| knowledge.units.current(enemy))
            .is_some()
    );
    assert_eq!(f.game.systems.npc.city_state_threats.published(city), None);
    publish_city_build(&f.rules, &mut f.game, city);
    assert_eq!(
        f.game.systems.npc.city_state_threats.published(city),
        Some(true)
    );
    let saved = serde_json::to_string(&f.game).unwrap();
    f.game = serde_json::from_str(&saved).unwrap();
    f.game.units.get_mut(enemy).unwrap().plot = PlotId(6);
    for _ in 0..2 {
        f.game.turn += 1;
        scan(&mut f);
        publish_city_build(&f.rules, &mut f.game, city);
        assert_eq!(
            f.game.systems.npc.city_state_threats.published(city),
            Some(true)
        );
    }
    f.game.turn += 1;
    scan(&mut f);
    assert_eq!(
        f.game.systems.npc.city_state_threats.published(city),
        Some(true)
    );
    publish_city_build(&f.rules, &mut f.game, city);
    assert_eq!(
        f.game.systems.npc.city_state_threats.published(city),
        Some(false)
    );
    crate::npc::city_state_improvements::remove_city(&mut f.game, city);
    assert_eq!(f.game.systems.npc.city_state_threats.published(city), None);
}

#[test]
fn late_targets_publication_refreshes_sightings_without_aging_twice() {
    use crate::npc::opening_combat;

    let mut f = Fixture::new();
    f.game.world.difficulty = Some(crate::setup::DifficultySettings {
        level: crate::setup::GameDifficulty::Prince,
        human_player: MAJOR,
    });
    f.game.active_player = f.owner;
    f.game.systems.npc.opening_combat = Some(Default::default());
    let owner = f.game.players.get_mut(f.owner).unwrap();
    owner.capital = Some(f.city);
    owner.cities.push(f.city);
    f.add_warrior(f.owner, CENTER);
    let lost = f.add_warrior(MAJOR, PlotId(1));

    let begin = |f: &mut Fixture| {
        crate::visibility::refresh_visibility(&f.rules, &mut f.game);
        opening_combat::begin_activation(&f.rules, &mut f.game, f.owner);
        opening_combat::freeze_city_build(&f.rules, &mut f.game, f.owner);
    };
    begin(&mut f);
    opening_combat::scan_for_city_build(&f.rules, &mut f.game);
    f.game.units.get_mut(lost).unwrap().plot = PlotId(6);
    f.game.turn += 1;
    begin(&mut f);
    opening_combat::scan(&f.rules, &mut f.game);
    assert!(opening_combat::targets_sightings(&f.game, f.owner).is_none());
    assert_eq!(
        opening_combat::assault_sightings(&f.game, f.owner)
            .find(|seen| seen.owner == MAJOR)
            .unwrap()
            .age,
        0
    );
    opening_combat::scan_for_city_build(&f.rules, &mut f.game);

    let ages = |f: &Fixture| {
        opening_combat::targets_sightings(&f.game, f.owner)
            .unwrap()
            .filter(|sighting| sighting.owner != f.owner)
            .map(|sighting| (sighting.owner, sighting.age))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(ages(&f), BTreeMap::from([(MAJOR, 1)]));
    f.add_warrior(OTHER_MAJOR, PlotId(1));
    crate::visibility::refresh_visibility(&f.rules, &mut f.game);
    opening_combat::scan(&f.rules, &mut f.game);
    assert_eq!(ages(&f), BTreeMap::from([(MAJOR, 1), (OTHER_MAJOR, 0)]));
    assert!(
        opening_combat::assault_sightings(&f.game, f.owner)
            .all(|sighting| sighting.owner != OTHER_MAJOR)
    );
}
