//! Synthetic public-description profile, not native parity.
use c6_sim::tactics::PromotionId;
use c6_sim::model::CivilizationKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/legacy_fortifications.rs"]
mod legacy_fortifications;
use c6_sim::{
    civilization::enkidu as e,
    diplomacy::{self as d, Alliance, AllianceKind},
    hex::Board,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics::{self, Command, PillageTarget},
};
fn fixture() -> (Ruleset, Game) {
    let r = Ruleset::stock();
    let mut g = new_game(
        &r,
        GameConfig {
            width: 20,
            height: 12,
            major_players: 4,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.board = Board::new(20, 12, false, Plot::default());
    g.units = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.visible.extend((0..240).map(PlotId));
    }
    g.players.get_mut(PlayerId(0)).unwrap().leader = Some(LeaderKind::Gilgamesh);
    for p in [0, 1, 3] {
        g.diplomacy.relation_mut(PlayerId(p), PlayerId(2)).at_war = true;
    }
    (r, g)
}
fn unit(g: &mut Game, owner: u32, plot: u32) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind: UnitKind::Warrior,
        plot: PlotId(plot),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(10),
        attacks_remaining: 1,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn ally(g: &mut Game, b: u32) {
    g.systems.diplomacy.alliances.insert(
        Diplomacy::key(PlayerId(0), PlayerId(b)),
        Alliance {
            a: PlayerId(0),
            b: PlayerId(b),
            kind: AllianceKind::Military,
            experience: 0,
            until: 100,
            boost_elapsed: 0,
        },
    );
}
#[test]
fn nearest_radius_ties_bilateral_multiple_and_current_ownership() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, 40);
    let b = unit(&mut g, 1, 45);
    assert_eq!(g.board.distance(PlotId(40), PlotId(45)), Some(5));
    assert_eq!(e::recipient(&r, &g, a, PlayerId(2)).unwrap().unit, b);
    g.units.get_mut(b).unwrap().plot = PlotId(46);
    assert_eq!(e::recipient(&r, &g, a, PlayerId(2)), None);
    g.units.get_mut(b).unwrap().plot = PlotId(41);
    let c = unit(&mut g, 3, 41);
    assert_eq!(e::recipient(&r, &g, a, PlayerId(2)).unwrap().unit, b);
    assert_eq!(e::recipient(&r, &g, b, PlayerId(2)).unwrap().unit, a);
    let chosen = e::recipient(&r, &g, a, PlayerId(2));
    e::share_xp(&mut g, chosen, 100);
    assert_eq!(g.units.get(b).unwrap().experience, 15);
    assert_eq!(g.units.get(c).unwrap().experience, 0);
    assert_eq!(g.units.get(a).unwrap().experience, 0);
    g.units.get_mut(b).unwrap().owner = PlayerId(0); // levied/current ownership
    assert_eq!(e::recipient(&r, &g, a, PlayerId(2)).unwrap().unit, c);
}
#[test]
fn common_foe_required_but_formal_alliance_only_for_strength_and_declaration() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, 40);
    unit(&mut g, 1, 41);
    assert!(e::recipient(&r, &g, a, PlayerId(2)).is_some());
    assert_eq!(
        c6_sim::civilization::complete::alliance_common_war_experience(
            &r,
            &g,
            PlayerId(0),
            PlayerId(1)
        ),
        50
    );
    assert_eq!(e::strength(&r, &g, PlayerId(0), PlayerId(2)), 0);
    ally(&mut g, 1);
    assert_eq!(e::strength(&r, &g, PlayerId(0), PlayerId(2)), 5);
    assert_eq!(d::alliance_combat_bonus(&g, PlayerId(0), PlayerId(2)), 5);
    assert_eq!(e::strength(&r, &g, PlayerId(1), PlayerId(2)), 0);
    assert!(e::declaration_exempt(&r, &g, PlayerId(0), PlayerId(2)));
    g.turn = 100;
    assert_eq!(e::strength(&r, &g, PlayerId(0), PlayerId(2)), 0);
    assert!(!e::declaration_exempt(&r, &g, PlayerId(0), PlayerId(2)));
    assert!(e::recipient(&r, &g, a, PlayerId(2)).is_some());
    g.diplomacy.relation_mut(PlayerId(1), PlayerId(2)).at_war = false;
    assert!(e::recipient(&r, &g, a, PlayerId(2)).is_none());
}
fn pillage(r: &Ruleset, g: &mut Game, actor: u32, a: UnitId, kind: ImprovementKind) {
    let plot = g.units.get(a).unwrap().plot;
    let t = g.board.get_mut(plot).unwrap();
    t.owner = Some(PlayerId(2));
    t.improvement = Some(Improvement {
        kind,
        pillaged: false,
    });
    let c = Command::Pillage {
        unit: a,
        target: PillageTarget::Improvement,
    };
    tactics::validate(r, g, PlayerId(actor), &c).unwrap();
    tactics::apply(r, g, PlayerId(actor), c);
}
#[test]
fn lethal_ground_encounter_shares_real_xp_and_promotion_choice() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, 40);
    let victim = unit(&mut g, 2, 41);
    let b = unit(&mut g, 1, 42);
    g.units.get_mut(victim).unwrap().hp = 1;
    g.units.get_mut(b).unwrap().experience = 14;
    g.units.get_mut(b).unwrap().training_experience_percent = 1000;
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    let before = sim.game.rng.clone();
    sim.execute(
        PlayerId(0),
        c6_sim::engine::Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker: a,
            target: c6_sim::engine::AttackTarget::Unit(victim),
        },
    )
    .unwrap();
    assert!(!sim.game.units.contains(victim));
    let earned = sim.game.units.get(a).unwrap().experience;
    assert!(earned > 0);
    assert!(earned < 8);
    assert_eq!(sim.game.units.get(b).unwrap().experience, 15);
    // The ally selects its promotion during its own activation.
    sim.game.active_player = PlayerId(1);
    assert!(
        sim.player_view()
            .unwrap()
            .promotion_options(b)
            .next()
            .is_some()
    );
    assert_eq!(before.map, sim.game.rng.map);
    assert_eq!(before.policy, sim.game.rng.policy);
}
#[test]
fn shared_norway_mine_science_finishes_research() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 1, 40);
    unit(&mut g, 0, 41);
    {
        let p = g.players.get_mut(PlayerId(1)).unwrap();
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Norway));
        p.leader = Some(LeaderKind::HaraldHardrada);
    }
    let cost = c6_sim::research::full_cost(
        &r,
        &g,
        c6_sim::research::ResearchKind::Technology,
        &ResearchKey::Technology(TechnologyId::Pottery),
    )
    .unwrap();
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    p.research
        .investments
        .insert(ResearchKey::Technology(TechnologyId::Pottery), cost - 1);
    pillage(&r, &mut g, 1, a, ImprovementKind::Mine);
    assert!(
        g.players
            .get(PlayerId(0))
            .unwrap()
            .technologies
            .contains(&TechnologyId::Pottery)
    );
}
fn city(g: &mut Game, owner: u32, plot: u32) -> CityId {
    let c = g.cities.insert(City {
        owner: PlayerId(owner),
        founder: PlayerId(owner),
        plot: PlotId(plot),
        hp: 200,
        population: 4,
        ..Default::default()
    });
    legacy_fortifications::perimeter(g, c);
    g.players.get_mut(PlayerId(owner)).unwrap().cities.push(c);
    let t = g.board.get_mut(PlotId(plot)).unwrap();
    t.city = Some(c);
    t.owner = Some(PlayerId(owner));
    c
}
#[test]
fn actual_city_attack_and_air_encounter_share_without_extra_rng() {
    let (r, mut g) = fixture();
    let a = unit(&mut g, 0, 40);
    let b = unit(&mut g, 1, 42);
    let c = city(&mut g, 2, 41);
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(
        PlayerId(0),
        c6_sim::engine::Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker: a,
            target: c6_sim::engine::AttackTarget::City(c),
        },
    )
    .unwrap();
    assert!(sim.game.units.get(a).unwrap().experience > 0);
    assert_eq!(
        sim.game.units.get(a).unwrap().experience,
        sim.game.units.get(b).unwrap().experience
    );
    let (r, mut g) = fixture();
    city(&mut g, 0, 40);
    city(&mut g, 2, 44);
    let a = unit(&mut g, 0, 40);
    g.units.get_mut(a).unwrap().kind = UnitKind::Fighter;
    let target = unit(&mut g, 2, 44);
    g.units.get_mut(target).unwrap().kind = UnitKind::Fighter;
    let b = unit(&mut g, 1, 41);
    g.players.get_mut(PlayerId(2)).unwrap().leader = Some(LeaderKind::Gilgamesh);
    g.diplomacy.relation_mut(PlayerId(3), PlayerId(2)).at_war = false;
    g.diplomacy.relation_mut(PlayerId(3), PlayerId(0)).at_war = true;
    let defending_ally = unit(&mut g, 3, 45);
    c6_sim::air::reconcile(&r, &mut g);
    g.units.get_mut(target).unwrap().plot = PlotId(43);
    g.systems.air.aircraft.get_mut(&target).unwrap().patrol = Some(PlotId(43));
    let mut sim = c6_sim::engine::Simulator {
        rules: r.into(),
        game: g,
    };
    let mut expected_rng = sim.game.rng.clone();
    expected_rng.gameplay.below(12);
    expected_rng.gameplay.below(12);
    sim.execute(
        PlayerId(0),
        c6_sim::engine::Command::System(c6_sim::systems::SystemCommand::Air(
            c6_sim::air::Command::Strike {
                unit: a,
                target: c6_sim::air::Target::Unit(target),
            },
        )),
    )
    .unwrap();
    assert!(sim.game.units.get(a).unwrap().experience > 0);
    assert_eq!(
        sim.game.units.get(a).unwrap().experience,
        sim.game.units.get(b).unwrap().experience
    );
    assert!(sim.game.units.get(target).unwrap().experience > 0);
    assert_eq!(
        sim.game.units.get(target).unwrap().experience,
        sim.game.units.get(defending_ally).unwrap().experience
    );
    assert_eq!(sim.game.rng, expected_rng);
}
#[test]
fn coastal_infrastructure_raid_shares_pillage_and_credits_scaled_loot_to_the_raider() {
    use c6_sim::{engine, systems::SystemCommand};
    use std::sync::Arc;

    for (saved_speed, loot) in [(0, 5000), (67, 3300), (300, 15000)] {
        let (mut r, mut g) = fixture();
        r.policies.retain(|key, _| key == PolicyKind::Raid);
        g.systems.environment.speed_percent = saved_speed;
        let actor = PlayerId(0);
        let ally = PlayerId(1);
        let a = unit(&mut g, 0, 40);
        unit(&mut g, 1, 42);
        g.units.get_mut(a).unwrap().kind = UnitKind::Privateer;
        g.units
            .get_mut(a)
            .unwrap()
            .promotions
            .insert_id(PromotionId::Loot);
        g.board.get_mut(PlotId(40)).unwrap().terrain = Terrain::Coast;
        let t = g.board.get_mut(PlotId(41)).unwrap();
        t.owner = Some(PlayerId(2));
        t.improvement = Some(Improvement {
            kind: ImprovementKind::Mine,
            pillaged: false,
        });

        let player = g.players.get_mut(actor).unwrap();
        player.government = Some(GovernmentKind::ClassicalRepublic);
        player.civics.insert(CivicId::MilitaryTraining);
        let baseline = tactics::pillage_reward(
            &r,
            &g,
            actor,
            tactics::PillageSource::Improvement(ImprovementKind::Mine),
        )
        .unwrap()
        .0
        .gold;
        let mut sim = engine::Simulator {
            rules: Arc::new(r),
            game: g,
        };
        sim.execute(
            actor,
            engine::Command::SetPolicies {
                policies: vec![PolicyKind::Raid],
            },
        )
        .unwrap();
        let base_gold = tactics::pillage_reward(
            &sim.rules,
            &sim.game,
            actor,
            tactics::PillageSource::Improvement(ImprovementKind::Mine),
        )
        .unwrap()
        .0
        .gold;
        assert!(base_gold > baseline);

        let before = [actor, ally].map(|id| sim.game.players.get(id).unwrap().gold.cents());
        let c = engine::Command::System(SystemCommand::Tactics(Command::CoastalRaid {
            unit: a,
            plot: PlotId(41),
            target: PillageTarget::Improvement,
        }));
        sim.execute(actor, c.clone()).unwrap();
        assert!(sim.execute(actor, c).is_err());
        for ((id, before), bonus) in [actor, ally].into_iter().zip(before).zip([loot, 0]) {
            assert_eq!(
                sim.game.players.get(id).unwrap().gold.cents() - before,
                base_gold + bonus
            );
        }
    }
}

#[test]
fn coastal_tribal_village_awards_loot_in_addition_to_the_village_reward() {
    use c6_sim::{engine, systems::SystemCommand};
    use std::sync::Arc;

    let (r, mut g) = fixture();
    g.systems.environment.speed_percent = 300;
    let actor = PlayerId(0);
    let a = unit(&mut g, 0, 40);
    let village = PlotId(41);
    g.units.get_mut(a).unwrap().kind = UnitKind::Privateer;
    g.board.get_mut(PlotId(40)).unwrap().terrain = Terrain::Coast;
    c6_sim::npc::place_village(&mut g, village).unwrap();

    let rules = Arc::new(r);
    let mut plain = engine::Simulator {
        rules: rules.clone(),
        game: g.clone(),
    };
    let mut promoted = engine::Simulator { rules, game: g };
    promoted
        .game
        .units
        .get_mut(a)
        .unwrap()
        .promotions
        .insert_id(PromotionId::Loot);
    let c = engine::Command::System(SystemCommand::Tactics(Command::CoastalRaid {
        unit: a,
        plot: village,
        target: PillageTarget::TribalVillage,
    }));
    plain.execute(actor, c.clone()).unwrap();
    promoted.execute(actor, c).unwrap();
    assert!(!promoted.game.systems.npc.villages.contains(&village));
    assert_eq!(
        promoted.game.players.get(actor).unwrap().gold.cents(),
        plain.game.players.get(actor).unwrap().gold.cents() + 15000
    );
}
#[test]
fn ruleset_trait_removal_and_custom_install_control_all_benefits() {
    use c6_sim::civilization::{Ability, traits::Trait};
    let (mut r, mut g) = fixture();
    let a = unit(&mut g, 0, 40);
    unit(&mut g, 1, 41);
    ally(&mut g, 1);
    r.leaders
        .get_mut(LeaderKind::Gilgamesh)
        .unwrap()
        .abilities
        .retain(|a| !matches!(a, Ability::Rule(Trait::Enkidu)));
    assert!(e::recipient(&r, &g, a, PlayerId(2)).is_none());
    assert_eq!(
        c6_sim::civilization::complete::alliance_common_war_experience(
            &r,
            &g,
            PlayerId(0),
            PlayerId(1)
        ),
        0
    );
    assert_eq!(e::strength(&r, &g, PlayerId(0), PlayerId(2)), 0);
    assert!(!e::declaration_exempt(&r, &g, PlayerId(0), PlayerId(2)));
    g.players.get_mut(PlayerId(0)).unwrap().leader = Some(LeaderKind::Trajan);
    r.leaders.insert(
        LeaderKind::Trajan,
        c6_sim::civilization::LeaderDef {
            abilities: vec![Ability::Rule(Trait::Enkidu)],
            ..Default::default()
        },
    );
    assert!(e::recipient(&r, &g, a, PlayerId(2)).is_some());
    assert_eq!(
        c6_sim::civilization::complete::alliance_common_war_experience(
            &r,
            &g,
            PlayerId(0),
            PlayerId(1)
        ),
        50
    );
    assert_eq!(e::strength(&r, &g, PlayerId(0), PlayerId(2)), 5);
    assert!(e::declaration_exempt(&r, &g, PlayerId(0), PlayerId(2)));
    g.players.get_mut(PlayerId(1)).unwrap().leader = Some(LeaderKind::Trajan);
    d::on_round(&r, &mut g);
    assert_eq!(
        g.systems.diplomacy.alliances[&Diplomacy::key(PlayerId(0), PlayerId(1))].experience,
        200
    );
}

#[test]
fn accepted_joint_war_uses_common_pretransaction_exemption_state() {
    let (r, mut g) = fixture();
    ally(&mut g, 1);
    g.players.get_mut(PlayerId(1)).unwrap().leader = Some(LeaderKind::Gilgamesh);
    for a in [0, 1] {
        g.players
            .get_mut(PlayerId(a))
            .unwrap()
            .civics
            .insert(CivicId::ForeignTrade);
        g.diplomacy.relation_mut(PlayerId(a), PlayerId(2)).at_war = false;
        for b in [0, 1, 2] {
            g.players
                .get_mut(PlayerId(a))
                .unwrap()
                .met
                .insert(PlayerId(b));
        }
    }
    for a in [0, 1] {
        g.players
            .get_mut(PlayerId(2))
            .unwrap()
            .met
            .insert(PlayerId(a));
    }
    d::apply(
        &r,
        &mut g,
        PlayerId(0),
        d::Command::Denounce {
            target: PlayerId(2),
        },
    );
    g.turn += 5;
    let terms = d::Terms {
        joint_wars: vec![PlayerId(2)],
        ..Default::default()
    };
    let propose = d::Command::Propose {
        target: PlayerId(1),
        give: terms.clone(),
        receive: terms,
        duration: 30,
    };
    d::validate(&r, &g, PlayerId(0), &propose).unwrap();
    d::apply(&r, &mut g, PlayerId(0), propose);
    let respond = d::Command::Respond {
        offer: 0,
        accept: true,
    };
    d::validate(&r, &g, PlayerId(1), &respond).unwrap();
    assert!(!e::declaration_exempt(&r, &g, PlayerId(0), PlayerId(2)));
    assert!(!e::declaration_exempt(&r, &g, PlayerId(1), PlayerId(2)));
    let events = d::apply(&r, &mut g, PlayerId(1), respond);
    assert!(
        c6_sim::systems::is_at_war(&g, PlayerId(0), PlayerId(2)),
        "{events:?}"
    );
    assert!(
        c6_sim::systems::is_at_war(&g, PlayerId(1), PlayerId(2)),
        "{events:?}"
    );
    assert_eq!(d::grievances(&g, PlayerId(2), PlayerId(0)), 125); // denouncement + Formal
    assert_eq!(d::grievances(&g, PlayerId(2), PlayerId(1)), 100);
}
