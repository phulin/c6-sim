use c6_sim::model::ImprovementKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::UnitKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    engine::*,
    ids::*,
    model::{PlayerKind, Production},
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;
fn sim() -> Simulator {
    sim_with_barbarians(false)
}
fn sim_with_barbarians(barbarians: bool) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians,
            ..GameConfig::default()
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}
fn found(s: &mut Simulator) -> CityId {
    let actor = s.game.active_player;
    crate::founding::found_first_city(s, actor);
    s.game.players.get(actor).unwrap().cities[0]
}
#[test]
fn invalid_command_is_byte_identical_and_rng_unchanged() {
    let mut s = sim();
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(PlayerId(1), Command::EndTurn).is_err());
    assert!(
        s.execute(
            PlayerId(0),
            Command::MoveUnit {
                unit: UnitId(0),
                to: PlotId(u32::MAX)
            }
        )
        .is_err()
    );
    assert_eq!(s.snapshot_json().unwrap(), before);
}
#[test]
fn founding_consumes_settler_and_creates_owned_center() {
    let mut s = sim();
    let actor = s.game.active_player;
    let units = s.game.units.len();
    let city = found(&mut s);
    let c = s.game.cities.get(city).unwrap();
    assert_eq!(c.owner, actor);
    assert_eq!(c.population, 1);
    assert_eq!(s.game.board.get(c.plot).unwrap().city, Some(city));
    assert_eq!(s.game.units.len(), units - 1);
    assert!(!c.worked_plots.is_empty());
}
#[test]
fn builder_charge_deletes_exhausted_unit() {
    let mut s = sim();
    let city = found(&mut s);
    let actor = s.game.active_player;
    let plot = s
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| {
            *p != s.game.cities.get(city).unwrap().plot && !s.game.board.get(*p).unwrap().hills
        })
        .unwrap();
    let tile = s.game.board.get_mut(plot).unwrap();
    tile.terrain = c6_sim::model::Terrain::Grassland;
    tile.feature = None;
    tile.resource = None;
    let unit = s.game.units.insert(c6_sim::model::Unit {
        owner: actor,
        kind: UnitKind::Builder,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        charges: 1,
        ..Default::default()
    });
    s.game.players.get_mut(actor).unwrap().units.push(unit);
    s.game.systems.geography.unit_gifts.insert(
        unit,
        [c6_sim::geography::Gift::WaterOfLife].into_iter().collect(),
    );
    s.execute(
        actor,
        Command::ImproveTile {
            builder: unit,
            plot,
            improvement: ImprovementKind::Farm,
        },
    )
    .unwrap();
    assert!(!s.game.units.contains(unit));
    assert!(!s.game.systems.geography.unit_gifts.contains_key(&unit));
    assert!(!s.game.players.get(actor).unwrap().units.contains(&unit));
    assert_eq!(
        s.game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .kind,
        ImprovementKind::Farm
    );
}
#[test]
fn production_research_growth_and_snapshot_resume() {
    let mut s = sim();
    let city = found(&mut s);
    let actor = s.game.active_player;
    let cost = s.rules.units[UnitKind::Warrior].cost;
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    )
    .unwrap();
    c6_sim::production::add(&s.rules, &mut s.game, city, cost).unwrap();
    let player = s.game.players.get_mut(actor).unwrap();
    player.research.investments.insert(
        ResearchKey::Technology(TechnologyId::Pottery),
        s.rules.technologies[&ResearchKey::Technology(TechnologyId::Pottery)].cost - 1,
    );
    player.civic_research.investments.insert(
        ResearchKey::Civic(CivicId::CodeOfLaws),
        s.rules.civics[&ResearchKey::Civic(CivicId::CodeOfLaws)].cost - 1,
    );
    s.execute(
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    let count = s.game.units.len();
    let mut resumed =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    let a = s.execute(actor, Command::EndTurn).unwrap();
    let b = resumed.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(a.events, b.events);
    assert_eq!(s.snapshot_json().unwrap(), resumed.snapshot_json().unwrap());
    assert_eq!(s.game.units.len(), count);
    assert_eq!(c6_sim::production::progress(&s.game, city), cost);
    let a = finish_other_opening(&mut s);
    let b = finish_other_opening(&mut resumed);
    assert_eq!(a.events, b.events);
    assert_eq!(s.snapshot_json().unwrap(), resumed.snapshot_json().unwrap());
    assert_eq!(s.game.units.len(), count + 1);
    assert!(
        s.game
            .players
            .get(actor)
            .unwrap()
            .technologies
            .contains(&TechnologyId::Pottery)
    );
    assert!(s.game.cities.get(city).unwrap().production.is_none());
    assert_eq!(s.game.active_player, actor);
}

fn finish_other_opening(s: &mut Simulator) -> Report {
    let actor = PlayerId(1);
    s.execute(
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    end_turn_through_free_cities(s, actor)
}

fn end_turn_through_free_cities(s: &mut Simulator, outgoing: PlayerId) -> Report {
    let free_cities = s
        .execute(outgoing, Command::EndTurn)
        .unwrap()
        .next_player
        .unwrap();
    assert_eq!(
        s.game.players.get(free_cities).unwrap().kind,
        PlayerKind::FreeCities
    );
    s.execute(free_cities, Command::EndTurn).unwrap()
}
#[test]
fn combat_draws_only_gameplay_rng_and_replays() {
    let mut s = sim();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let attacker = s
        .game
        .players
        .get(a)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| s.game.units.get(*id).unwrap().kind == UnitKind::Warrior)
        .unwrap();
    let plot = s.game.units.get(attacker).unwrap().plot;
    let target_plot = s.game.board.neighbors(plot)[0];
    let target = s.game.units.insert(c6_sim::model::Unit {
        owner: b,
        kind: UnitKind::Warrior,
        plot: target_plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game.players.get_mut(b).unwrap().units.push(target);
    s.game.diplomacy.relation_mut(a, b).at_war = true;
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let map = s.game.rng.map.clone();
    let policy = s.game.rng.policy.clone();
    let gameplay = s.game.rng.gameplay.clone();
    let mut copy =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    let cmd = Command::Attack {
        mode: c6_sim::engine::AttackMode::Melee,
        attacker,
        target: AttackTarget::Unit(target),
    };
    s.execute(a, cmd.clone()).unwrap();
    copy.execute(a, cmd).unwrap();
    assert_eq!(s.snapshot_json().unwrap(), copy.snapshot_json().unwrap());
    assert_ne!(gameplay, s.game.rng.gameplay);
    assert_eq!(map, s.game.rng.map);
    assert_eq!(policy, s.game.rng.policy);
    assert!(s.game.units.get(target).unwrap().hp < 100);
}
#[test]
fn wonder_completion_occupies_a_typed_plot_and_blocks_redevelopment() {
    let mut s = sim();
    let city = found(&mut s);
    let actor = s.game.active_player;
    let plot = s
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| s.game.board.get(*p).unwrap().city.is_none())
        .unwrap();
    let tile = s.game.board.get_mut(plot).unwrap();
    tile.terrain = c6_sim::model::Terrain::Desert;
    tile.hills = false;
    tile.resource = None;
    tile.feature = Some(c6_sim::model::Feature::Woods);
    tile.original_vegetation =
        c6_sim::model::OriginalVegetation::Intact(c6_sim::model::VegetationKind::Woods);
    tile.improvement = Some(c6_sim::model::Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend([TechnologyId::Masonry, TechnologyId::Mining]);
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let cleared_before = vegetation_fixture::removed(&s.game);
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Wonder {
                kind: WonderKind::Pyramids,
                plot,
                layout: Default::default(),
            },
        },
    )
    .unwrap();
    assert_eq!(vegetation_fixture::removed(&s.game), cleared_before + 1);
    let tile = s.game.board.get(plot).unwrap();
    assert!(tile.feature.is_none());
    assert!(tile.improvement.is_none());
    assert!(tile.wonder.is_none());
    assert_eq!(
        s.game.world.wonder_sites[&plot].status,
        c6_sim::production::ConstructionStatus::Placed
    );
    c6_sim::production::add(
        &s.rules,
        &mut s.game,
        city,
        s.rules.wonders[WonderKind::Pyramids].cost,
    )
    .unwrap();
    s.execute(
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    s.execute(actor, Command::EndTurn).unwrap();
    finish_other_opening(&mut s);
    assert_eq!(vegetation_fixture::removed(&s.game), cleared_before + 1);
    let tile = s.game.board.get(plot).unwrap();
    assert_eq!(tile.wonder, Some(WonderKind::Pyramids));
    assert!(tile.improvement.is_none());
    assert!(tile.feature.is_none());
    assert_eq!(s.game.world.wonders[&WonderKind::Pyramids], city);
    assert_eq!(
        s.game.world.wonder_sites[&plot].status,
        c6_sim::production::ConstructionStatus::Complete
    );
    assert!(
        c6_sim::query::can_produce(
            &s.rules,
            &s.game,
            city,
            &Production::District {
                kind: DistrictKind::Campus,
                plot,
                layout: Default::default()
            }
        )
        .is_err()
    );
    let builder = s.game.units.insert(c6_sim::model::Unit {
        owner: actor,
        kind: UnitKind::Builder,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        charges: 3,
        ..Default::default()
    });
    s.game.players.get_mut(actor).unwrap().units.push(builder);
    s.game.active_player = actor;
    let before = s.snapshot_json().unwrap();
    assert!(
        s.execute(
            actor,
            Command::ImproveTile {
                builder,
                plot,
                improvement: ImprovementKind::Farm
            }
        )
        .is_err()
    );
    assert_eq!(before, s.snapshot_json().unwrap());
    Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
}
#[test]
fn barbarian_attack_preserves_last_original_capital() {
    let mut s = sim_with_barbarians(true);
    let city = found(&mut s);
    let major = s.game.active_player;
    let barbarian = s
        .game
        .players
        .iter()
        .find_map(|(id, player)| {
            (player.kind == c6_sim::model::PlayerKind::Barbarian).then_some(id)
        })
        .unwrap();
    let plot = s.game.cities.get(city).unwrap().plot;
    let adjacent = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| !s.game.units.iter().any(|(_, u)| u.plot == *p))
        .unwrap();
    s.game.board.get_mut(adjacent).unwrap().terrain = c6_sim::model::Terrain::Grassland;
    let attacker = s.game.units.insert(c6_sim::model::Unit {
        owner: barbarian,
        kind: UnitKind::Warrior,
        plot: adjacent,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game
        .players
        .get_mut(barbarian)
        .unwrap()
        .units
        .push(attacker);
    s.game.cities.get_mut(city).unwrap().hp = 1;
    s.game.active_player = barbarian;
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let report = s
        .execute(
            barbarian,
            Command::Attack {
                mode: c6_sim::engine::AttackMode::Melee,
                attacker,
                target: AttackTarget::City(city),
            },
        )
        .unwrap();
    assert!(s.game.players.get(major).unwrap().alive);
    assert_eq!(s.game.cities.get(city).unwrap().owner, major);
    assert_eq!(s.game.cities.get(city).unwrap().hp, 1);
    assert_ne!(s.game.phase, c6_sim::model::Phase::Finished);
    assert!(s.game.world.winner.is_none());
    assert_eq!(report.next_player, Some(barbarian));
    Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
}
#[test]
fn movement_modifiers_apply_on_spawn_and_next_activation_without_refunding_spent_moves() {
    let mut s = sim();
    let city = found(&mut s);
    let actor = s.game.active_player;
    let other = PlayerId(1);
    let warrior = s
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| s.game.units.get(*id).unwrap().kind == UnitKind::Warrior)
        .unwrap();
    let base = s.rules.units[UnitKind::Warrior].movement;
    s.game.units.get_mut(warrior).unwrap().movement = c6_sim::MovementPoints::from_whole(0);
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::Mercantilism);
    configuration_fixture::select(&mut s, actor, &[PolicyKind::Logistics]);
    assert_eq!(
        s.game.units.get(warrior).unwrap().movement,
        c6_sim::MovementPoints::from_whole(0)
    );
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(100_000);
    let home = s.game.cities.get(city).unwrap();
    let reserve = home
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != home.plot
                && s.game
                    .board
                    .get(plot)
                    .is_some_and(c6_sim::query::is_passable_land)
        })
        .unwrap();
    s.game.units.get_mut(warrior).unwrap().plot = reserve;
    let old = s.game.units.ids().collect::<Vec<_>>();
    s.execute(
        actor,
        Command::Purchase {
            city,
            item: Production::Unit(UnitKind::Warrior.into()),
            currency: Currency::Gold,
        },
    )
    .unwrap();
    let purchased = s.game.units.ids().find(|id| !old.contains(id)).unwrap();
    let new_unit = s.game.units.get(purchased).unwrap();
    assert_eq!(new_unit.movement, c6_sim::MovementPoints::ZERO);
    assert_eq!(
        new_unit.movement_start,
        Some(c6_sim::MovementPoints::from_whole(base + 1))
    );
    s.game.units.get_mut(purchased).unwrap().hp = 80;
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    )
    .unwrap();
    s.execute(
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    s.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(
        s.game.units.get(warrior).unwrap().movement,
        c6_sim::MovementPoints::from_whole(0)
    );
    assert_eq!(s.game.units.get(purchased).unwrap().hp, 80);
    finish_other_opening(&mut s);
    assert_eq!(
        s.game.units.get(warrior).unwrap().movement,
        c6_sim::MovementPoints::from_whole(base + 1)
    );
    // The purchased unit missed readiness at the start of its creation turn.
    assert_eq!(s.game.units.get(purchased).unwrap().hp, 80);
    s.game.players.get_mut(actor).unwrap().free_configuration = true;
    configuration_fixture::select(&mut s, actor, &[]);
    assert_eq!(
        s.game.units.get(warrior).unwrap().movement,
        c6_sim::MovementPoints::from_whole(base + 1)
    );
    s.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(
        s.game.units.get(warrior).unwrap().movement,
        c6_sim::MovementPoints::from_whole(base + 1)
    );
    end_turn_through_free_cities(&mut s, other);
    assert_eq!(
        s.game.units.get(warrior).unwrap().movement,
        c6_sim::MovementPoints::from_whole(base)
    );
    assert_eq!(
        s.game.units.get(purchased).unwrap().movement,
        c6_sim::MovementPoints::from_whole(base)
    );
    assert_eq!(s.game.units.get(purchased).unwrap().hp, 100);
}

#[test]
fn stock_research_obligations_begin_with_the_first_city() {
    let mut s = sim();
    let actor = s.game.active_player;
    let research = Command::ChooseResearch {
        technology: TechnologyId::Pottery,
    };
    let civic = Command::ChooseCivic {
        civic: CivicId::CodeOfLaws,
    };
    let player = s.game.players.get_mut(actor).unwrap();
    player.civic_research.selected = None;

    let view = s.player_view().unwrap();
    assert!(view.obligations().is_empty());
    assert!(view.can_end_turn());
    assert!(view.allows(&research).unwrap());
    assert!(view.allows(&civic).unwrap());
    let cityless = s.snapshot_json().unwrap();
    let mut ended = Simulator::from_snapshot_json(s.rules.clone(), &cityless).unwrap();
    assert_eq!(
        ended.execute(actor, Command::EndTurn).unwrap().next_player,
        Some(PlayerId(1))
    );

    let city = found(&mut s);
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    )
    .unwrap();
    let view = s.player_view().unwrap();
    assert_eq!(
        view.obligations(),
        &[Obligation::Research, Obligation::Civic]
    );
    assert!(!view.can_end_turn());
    assert_eq!(
        s.execute(actor, Command::EndTurn).unwrap_err(),
        Error::Invalid("mandatory decisions remain".into())
    );
    s.execute(actor, research.clone()).unwrap();
    assert_eq!(s.player_view().unwrap().obligations(), &[Obligation::Civic]);
    s.execute(actor, civic.clone()).unwrap();
    assert!(s.player_view().unwrap().can_end_turn());

    let mut selected = Simulator::from_snapshot_json(s.rules.clone(), &cityless).unwrap();
    selected.execute(actor, research).unwrap();
    selected.execute(actor, civic).unwrap();
    let mut loaded =
        Simulator::from_snapshot_json(s.rules.clone(), &selected.snapshot_json().unwrap()).unwrap();
    let city = found(&mut loaded);
    assert_eq!(
        loaded.player_view().unwrap().obligations(),
        &[Obligation::Production(city)]
    );
    let player = loaded.game.players.get(actor).unwrap();
    assert_eq!(
        player.research.selected,
        Some(ResearchKey::Technology(TechnologyId::Pottery))
    );
    assert_eq!(
        player.civic_research.selected.as_ref(),
        Some(&ResearchKey::Civic(CivicId::CodeOfLaws))
    );
}

#[test]
fn cityless_players_can_end_the_turn_without_selecting_research() {
    let mut s = sim();
    let player = s.game.players.get_mut(s.game.active_player).unwrap();
    player.civic_research.selected = None;
    let actor = s.game.active_player;
    let mut session = s.decision_session();
    let view = session.player_view().unwrap();
    assert!(view.obligations().is_empty());
    assert!(view.can_end_turn());
    assert!(view.action_space().unwrap().contains(&Command::EndTurn));
    assert!(session.execute(actor, Command::EndTurn).is_ok());
}
