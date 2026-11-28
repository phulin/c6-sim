//! Synthetic public-documentation profile; no native parity claim.
use c6_sim::tactics::PromotionId;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::membership::CivicId;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    civilization::{Ability, traits::Trait},
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics::{self, Formation},
};
use std::sync::Arc;

fn scenario(naval: bool, size: u8, civics: &[CivicId]) -> (Simulator, UnitId, CityId) {
    let mut r = Ruleset::stock();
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
    g.systems.geography.unit_gifts.clear();
    g.systems.geography.fjord_visits.clear();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut g.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.original_vegetation = OriginalVegetation::Absent;
        p.hills = false;
        p.owner = None;
        p.improvement = None;
    }
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Zulu));
    p.leader = Some(LeaderKind::Shaka);
    p.civics.extend(civics.iter().copied());
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let plot = g.board.neighbors(PlotId(0))[0];
    if naval {
        g.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Coast;
    }
    let city = g.cities.insert(City {
        owner: PlayerId(1),
        founder: PlayerId(1),
        plot,
        hp: 1,
        population: 3,
        territory: [plot].into(),
        loyalty: 100,
        ..Default::default()
    });
    let center = g.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(center);
    g.players.get_mut(PlayerId(1)).unwrap().cities.push(city);
    let tile = g.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.owner = Some(PlayerId(1));
    tile.district = Some(center);
    let id = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: if naval {
            UnitKind::Galley
        } else {
            UnitKind::Warrior
        },
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        experience: 17,
        promotions: if naval {
            [PromotionId::Helmsman].into()
        } else {
            [PromotionId::Battlecry].into()
        },
        ..Default::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().units.push(id);
    if size > 1 {
        tactics::grant_formation(
            &r,
            &mut g,
            id,
            if size == 2 {
                Formation::CorpsOrFleet
            } else {
                Formation::ArmyOrArmada
            },
        )
        .unwrap();
    }
    configuration_fixture::repair_state(&mut r, &mut g, PlayerId(0));
    (
        Simulator {
            rules: Arc::new(r),
            game: g,
        },
        id,
        city,
    )
}
fn capture(s: &mut Simulator, id: UnitId, city: CityId) {
    s.execute(
        PlayerId(0),
        Command::Attack {
            mode: AttackMode::Melee,
            attacker: id,
            target: AttackTarget::City(city),
        },
    )
    .unwrap();
}
#[test]
fn installed_traits_control_award_and_land_unlocks() {
    for (isibongo, amabutho, civics, expected) in [
        (false, true, vec![CivicId::Mercenaries], 1),
        (true, false, vec![CivicId::Mercenaries], 1),
        (true, false, vec![CivicId::Nationalism], 2),
        (true, true, vec![CivicId::Mercenaries], 2),
    ] {
        let (mut s, id, city) = scenario(false, 1, &civics);
        let mut r = (*s.rules).clone();
        r.civilizations
            .get_mut(CivilizationKind::Zulu)
            .unwrap()
            .abilities
            .retain(|a| !matches!(a, Ability::Rule(Trait::Isibongo)));
        r.leaders
            .get_mut(LeaderKind::Shaka)
            .unwrap()
            .abilities
            .retain(|a| !matches!(a, Ability::Rule(Trait::Amabutho)));
        // Custom data grants the same mechanics to unrelated installed identities.
        let p = s.game.players.get_mut(PlayerId(0)).unwrap();
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        p.leader = Some(LeaderKind::Trajan);
        if isibongo {
            r.civilizations
                .get_mut(CivilizationKind::Rome)
                .unwrap()
                .abilities
                .push(Ability::Rule(Trait::Isibongo));
        }
        if amabutho {
            r.leaders
                .get_mut(LeaderKind::Trajan)
                .unwrap()
                .abilities
                .push(Ability::Rule(Trait::Amabutho));
        }
        s.rules = Arc::new(r);
        capture(&mut s, id, city);
        assert_eq!(tactics::formation(&s.game, id), expected);
    }
}
#[test]
fn snapshot_continuation_exposes_award_and_disposition_does_not_repeat_it() {
    let (mut s, id, city) = scenario(false, 1, &[CivicId::Mercenaries, CivicId::Nationalism]);
    crate::disable_domination(&mut s.game);
    let json = s.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    capture(&mut s, id, city);
    capture(&mut resumed, id, city);
    assert_eq!(s.snapshot_json().unwrap(), resumed.snapshot_json().unwrap());
    let mut resumed =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    for sim in [&mut s, &mut resumed] {
        sim.execute(
            PlayerId(0),
            Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
                city,
                disposition: c6_sim::systems::CaptureDisposition::Keep,
            }),
        )
        .unwrap();
        assert_eq!(tactics::formation(&sim.game, id), 2);
    }
    assert_eq!(s.snapshot_json().unwrap(), resumed.snapshot_json().unwrap());
}

#[test]
fn attacker_killed_in_city_combat_does_not_capture_or_award() {
    let (mut s, id, city) = scenario(false, 1, &[CivicId::Mercenaries, CivicId::Nationalism]);
    s.game.units.get_mut(id).unwrap().hp = 1;
    s.game
        .systems
        .tactics
        .strongest_melee
        .insert(PlayerId(1), 100);
    capture(&mut s, id, city);
    let center = s.game.cities.get(city).unwrap();
    assert_eq!((center.owner, center.hp), (PlayerId(1), 1));
    assert!(s.game.systems.pending_captures.is_empty());
    assert!(!s.game.units.contains(id));
    assert!(!s.game.systems.tactics.units.contains_key(&id));
}
