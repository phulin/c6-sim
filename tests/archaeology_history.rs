use c6_sim::model::ImprovementKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId};
use c6_sim::model::UnitKind;
use c6_sim::{
    MovementPoints, air,
    culture::{self, ArtifactType, Site, SiteHistory, SiteHistorySource, SiteKind},
    engine::{self, AttackMode, AttackTarget, Command, Simulator},
    ids::{PlayerId, PlotId, UnitId},
    model::{Era, Game, Improvement, OriginalVegetation, Player, PlayerKind, Terrain, Unit},
    npc,
    rules::Ruleset,
    setup::{GameConfig, StartEra, new_game},
    systems::SystemCommand,
    visibility,
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const BYSTANDER: PlayerId = PlayerId(2);

fn flat_match() -> Simulator {
    flat_match_with_rules(Ruleset::stock())
}

fn flat_match_with_rules(rules: Ruleset) -> Simulator {
    let rules = Arc::new(rules);
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment.hazards.clear();
    game.board.cliff_edges.clear();
    // Sight-driven River naming would advance gameplay RNG in these archaeology fixtures.
    game.board.clear_rivers();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
    }
    for tile in &mut game.board.plots {
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.resource = None;
    }
    game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    Simulator::new(rules, game).unwrap()
}

fn unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: UnitKind, hp: i32) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind,
        hp,
        plot,
        movement: MovementPoints::from_whole(3),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn fight(sim: &mut Simulator, from: PlotId, to: PlotId, kind: UnitKind, defending_wins: bool) {
    let (attack_hp, defend_hp) = if defending_wins { (1, 100) } else { (100, 1) };
    let attacker = unit(&mut sim.game, ACTOR, from, kind, attack_hp);
    let target = unit(&mut sim.game, RIVAL, to, kind, defend_hp);
    attack(sim, ACTOR, attacker, target, AttackMode::Melee);
    assert!(
        !sim.game
            .units
            .contains(if defending_wins { attacker } else { target })
    );
}

fn attack(
    sim: &mut Simulator,
    actor: PlayerId,
    attacker: UnitId,
    target: UnitId,
    mode: AttackMode,
) {
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        actor,
        Command::Attack {
            attacker,
            target: AttackTarget::Unit(target),
            mode,
        },
    )
    .unwrap();
}

fn add_barbarian(sim: &mut Simulator) -> PlayerId {
    let barbarian = sim.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        civilization: Some(PlayerCivilization::Barbarian),
        ..Default::default()
    });
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, barbarian);
    barbarian
}

fn grant_civic(sim: &mut Simulator, civic: CivicId, plot: PlotId) {
    let actor = sim.game.active_player;
    let scout = unit(&mut sim.game, actor, plot, UnitKind::Scout, 100);
    assert!(engine::grant_research(&sim.rules, &mut sim.game, actor, &civic.into(), true).unwrap());
    let kind = if civic == CivicId::NaturalHistory {
        SiteKind::Antiquity
    } else {
        SiteKind::Shipwreck
    };
    assert!(
        sim.game
            .systems
            .culture
            .generated_site_kinds
            .contains(&kind)
    );
    let rng = sim.game.rng.clone();
    // Civic completion can require a new policy loadout before ordinary orders.
    let action = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|command| matches!(command, Command::SetPolicies { .. }))
        .unwrap_or(Command::SkipUnit { unit: scout });
    sim.execute(actor, action).unwrap();
    assert_eq!(sim.game.rng, rng);
}

fn observed_site(sim: &Simulator, plot: PlotId) -> Option<Site> {
    sim.player_view().unwrap().archaeology_site(plot).cloned()
}

#[test]
fn military_defeats_supply_independent_land_and_naval_artifact_provenance() {
    let mut sim = flat_match();
    let land = PlotId(100);
    let water = PlotId(127);
    let disband = PlotId(206);
    for plot in (126..136).map(PlotId) {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    sim.game.world.era = Era::Classical;
    sim.game.players.get_mut(ACTOR).unwrap().era = Era::Medieval;
    sim.game.players.get_mut(RIVAL).unwrap().era = Era::Modern;
    // A distant reserve keeps the first loss from ending the actor's turn.
    unit(&mut sim.game, ACTOR, PlotId(350), UnitKind::Warrior, 100);
    fight(&mut sim, PlotId(99), land, UnitKind::Warrior, true);
    sim.game.world.era = Era::Medieval;
    fight(&mut sim, PlotId(126), water, UnitKind::Galley, false);
    let dismissed = unit(&mut sim.game, ACTOR, disband, UnitKind::Warrior, 100);
    sim.execute(ACTOR, Command::DisbandUnit { unit: dismissed })
        .unwrap();
    let state = &sim.game.systems.culture;
    assert!(state.sites.is_empty());
    assert_eq!(state.stock_site_history.len(), 2);
    for (index, (plot, kind, era)) in [
        (land, SiteKind::Antiquity, Era::Classical),
        (water, SiteKind::Shipwreck, Era::Medieval),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            state.stock_site_history[index],
            (
                plot,
                SiteHistory {
                    era,
                    source: SiteHistorySource::Battle {
                        kind,
                        participants: [ACTOR, RIVAL]
                    },
                    actor_era: Some(Era::Medieval),
                    target_era: Some(Era::Modern),
                }
            )
        );
        assert!(observed_site(&sim, plot).is_none());
    }

    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(snapshot, replay.snapshot_json().unwrap());
    let mut old: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let old_culture = old["game"]["systems"]["culture"].as_object_mut().unwrap();
    old_culture.remove("site_history");
    old_culture.remove("stock_site_history");
    old_culture.remove("generated_site_kinds");
    let mut restored_old =
        Simulator::from_snapshot_json(sim.rules.clone(), &old.to_string()).unwrap();
    assert!(restored_old.game.systems.culture.site_history.is_empty());
    grant_civic(&mut restored_old, CivicId::NaturalHistory, PlotId(207));
    let fallback = &restored_old.game.systems.culture.sites;
    assert_eq!(fallback.len(), 18);
    assert!(fallback.values().all(|site| site.era <= Era::Industrial));
    assert!(fallback.values().all(|site| site.civilizations.len() == 2));

    let mut malformed: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    malformed["game"]["systems"]["culture"]["stock_site_history"][0][1]["source"]["Battle"]["participants"] =
        serde_json::json!([ACTOR, ACTOR]);
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &malformed.to_string()).is_err());

    for next in [&mut sim, &mut replay] {
        next.game.world.era = Era::Modern;
        // The losing attacker no longer provides visibility over the target plot.
        grant_civic(next, CivicId::NaturalHistory, PlotId(99));
        let site = observed_site(next, land).unwrap();
        assert_eq!(site.kind, SiteKind::Antiquity);
        assert_eq!(site.era, Era::Medieval);
        assert_eq!(site.civilizations, [ACTOR, RIVAL]);
        assert_eq!(site.historical_era_for(RIVAL), Some(Era::Industrial));
        assert_eq!(site.historical_era_for(ACTOR), Some(Era::Medieval));
        assert_eq!(
            site.provenance.unwrap().artifact_type,
            ArtifactType::LandBattle
        );
        assert_eq!(next.game.systems.culture.stock_site_history.len(), 1);
        assert_eq!(next.game.systems.culture.stock_site_history[0].0, water);
        assert!(!next.game.systems.culture.sites.contains_key(&water));
        next.game
            .players
            .get_mut(BYSTANDER)
            .unwrap()
            .visible
            .insert(land);
        next.game.active_player = BYSTANDER;
        assert!(observed_site(next, land).is_none());
        next.game.active_player = ACTOR;

        grant_civic(next, CivicId::CulturalHeritage, PlotId(208));
        let site = observed_site(next, water).unwrap();
        assert_eq!(site.kind, SiteKind::Shipwreck);
        assert_eq!(site.era, Era::Medieval);
        assert_eq!(site.civilizations, [ACTOR, RIVAL]);
        assert_eq!(site.historical_era_for(ACTOR), Some(Era::Medieval));
        assert_eq!(site.historical_era_for(RIVAL), Some(Era::Industrial));
        assert_eq!(
            site.provenance.unwrap().artifact_type,
            ArtifactType::NavalBattle
        );
        assert!(next.game.systems.culture.stock_site_history.is_empty());
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    let fresh_battle = PlotId(210);
    fight(
        &mut sim,
        PlotId(209),
        fresh_battle,
        UnitKind::Warrior,
        false,
    );
    culture::on_round(&sim.rules, &mut sim.game);
    assert!(sim.game.systems.culture.stock_site_history.is_empty());
    assert!(!sim.game.systems.culture.sites.contains_key(&fresh_battle));
}

#[test]
fn lethal_anti_air_support_records_the_original_primary_target() {
    let mut sim = flat_match();
    let from = PlotId(126);
    let to = PlotId(127);
    sim.game.board.get_mut(to).unwrap().terrain = Terrain::Coast;
    sim.game.players.get_mut(ACTOR).unwrap().era = Era::Modern;
    sim.game.players.get_mut(RIVAL).unwrap().era = Era::Industrial;
    sim.game.diplomacy.relation_mut(ACTOR, BYSTANDER).at_war = true;
    unit(&mut sim.game, ACTOR, from, UnitKind::Scout, 100);
    let striker = unit(&mut sim.game, ACTOR, from, UnitKind::Biplane, 1);
    let defender = unit(&mut sim.game, RIVAL, to, UnitKind::Ironclad, 100);
    unit(
        &mut sim.game,
        BYSTANDER,
        PlotId(128),
        UnitKind::MobileSam,
        100,
    );
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(visibility::unit_visible(
        &sim.rules, &sim.game, ACTOR, defender
    ));
    sim.execute(
        ACTOR,
        Command::System(SystemCommand::Air(air::Command::Strike {
            unit: striker,
            target: air::Target::Unit(defender),
        })),
    )
    .unwrap();
    assert!(!sim.game.units.contains(striker));
    assert!(sim.game.units.get(defender).unwrap().hp < 100);
    let [(plot, history)] = sim.game.systems.culture.stock_site_history.as_slice() else {
        panic!("expected one historical combat record");
    };
    assert_eq!(*plot, to);
    assert_eq!(history.actor_era, Some(Era::Modern));
    assert_eq!(history.target_era, Some(Era::Industrial));
    assert_eq!(
        history.source,
        SiteHistorySource::Battle {
            kind: SiteKind::Shipwreck,
            participants: [ACTOR, RIVAL],
        },
    );
}

#[test]
fn an_embarked_land_unit_can_supply_stock_shipwreck_history() {
    let mut sim = flat_match();
    let from = PlotId(126);
    let target = PlotId(127);
    for plot in [from, target] {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    let galley = unit(&mut sim.game, ACTOR, from, UnitKind::Galley, 100);
    let warrior = unit(&mut sim.game, RIVAL, target, UnitKind::Warrior, 1);
    sim.game.units.get_mut(warrior).unwrap().embarked = true;
    attack(&mut sim, ACTOR, galley, warrior, AttackMode::Melee);
    assert!(!sim.game.units.contains(warrior));
    let [(plot, history)] = sim.game.systems.culture.stock_site_history.as_slice() else {
        panic!("expected one historical combat record");
    };
    assert_eq!(*plot, target);
    assert_eq!(
        history.source,
        SiteHistorySource::Battle {
            kind: SiteKind::Shipwreck,
            participants: [ACTOR, RIVAL],
        },
    );
}

#[test]
fn historical_sites_fit_the_budget_and_respect_authored_and_exhausted_plots() {
    let mut sim = flat_match();
    let authored = PlotId(100);
    let depleted = PlotId(101);
    let developed = PlotId(102);
    sim.game.board.get_mut(developed).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    let state = &mut sim.game.systems.culture;
    state.exhausted_sites.insert(depleted);
    state.sites.insert(
        authored,
        Site {
            kind: SiteKind::Antiquity,
            era: Era::Medieval,
            civilizations: vec![BYSTANDER],
            provenance: None,
        },
    );
    for plot in 100..110 {
        state.site_history.insert(
            PlotId(plot),
            SiteHistory {
                era: Era::Classical,
                source: SiteHistorySource::TribalVillage { collector: ACTOR },
                actor_era: None,
                target_era: None,
            },
        );
    }
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .civics
        .insert(CivicId::NaturalHistory);
    let snapshot = sim.snapshot_json().unwrap();
    let mut legacy = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let replay = &legacy.game;
    assert!(
        replay
            .systems
            .culture
            .generated_site_kinds
            .contains(&SiteKind::Antiquity)
    );
    let state = &replay.systems.culture;
    assert_eq!(state.sites.len(), 19);
    assert_eq!(state.sites[&authored].civilizations, [BYSTANDER]);
    assert_eq!(state.sites[&authored].era, Era::Medieval);
    assert!(!state.sites.contains_key(&depleted));
    assert!(!state.sites.contains_key(&developed));
    for &plot in state.sites.keys().filter(|&&plot| plot != authored) {
        assert!(
            replay
                .board
                .neighbors(plot)
                .into_iter()
                .all(|neighbor| neighbor == authored || !state.sites.contains_key(&neighbor))
        );
    }
    assert!(state.sites.values().any(|site| site.era == Era::Classical));
    assert!(state.site_history.is_empty());
    let before = legacy.snapshot_json().unwrap();
    culture::on_round(&legacy.rules, &mut legacy.game);
    assert_eq!(before, legacy.snapshot_json().unwrap());
}

#[test]
fn fallback_attribution_counts_selected_history_and_draws_the_first_origins_era() {
    let mut sim = flat_match();
    let city_state = sim.game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        era: Era::Renaissance,
        ..Default::default()
    });
    let rival = sim.game.players.get_mut(RIVAL).unwrap();
    rival.alive = false;
    rival.era = Era::Modern;
    sim.game.players.get_mut(ACTOR).unwrap().era = Era::Ancient;
    let historic = PlotId(100);
    let low = PlotId(104);
    let high = PlotId(107);
    for tile in &mut sim.game.board.plots {
        tile.terrain = Terrain::Mountain;
    }
    for plot in [historic, low, high] {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    }
    let state = &mut sim.game.systems.culture;
    state.people_effects.starting_plots = [
        (ACTOR, PlotId(106)),
        (RIVAL, low),
        (BYSTANDER, PlotId(109)),
        (city_state, PlotId(108)),
    ]
    .into();
    state.stock_site_history.push((
        historic,
        SiteHistory {
            era: Era::Classical,
            source: SiteHistorySource::Battle {
                kind: SiteKind::Antiquity,
                participants: [ACTOR, BYSTANDER],
            },
            actor_era: Some(Era::Ancient),
            target_era: Some(Era::Classical),
        },
    ));
    sim.game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(1);
    let mut expected_rng = sim.game.rng.clone();
    assert_eq!(expected_rng.gameplay.below(14), Some(3));
    assert_eq!(expected_rng.gameplay.below(27), Some(15));

    assert!(
        engine::grant_research(
            &sim.rules,
            &mut sim.game,
            ACTOR,
            &ResearchKey::Civic(CivicId::NaturalHistory),
            true
        )
        .unwrap()
    );
    let sites = &sim.game.systems.culture.sites;
    assert_eq!(sites.len(), 3);
    assert_eq!(sites[&historic].civilizations, [ACTOR, BYSTANDER]);
    assert_eq!(sites[&high].civilizations, [city_state, ACTOR]);
    assert_eq!(sites[&low].civilizations, [RIVAL, ACTOR]);
    assert_eq!(sites[&high].era, Era::Ancient);
    assert_eq!(sites[&low].era, Era::Medieval);
    for plot in [high, low] {
        let site = &sites[&plot];
        let provenance = site.provenance.unwrap();
        assert_eq!(provenance.artifact_type, ArtifactType::LandBattle);
        assert_eq!(provenance.actor.era, site.era);
        assert_eq!(provenance.target.unwrap().era, site.era);
    }
    assert_eq!(sim.game.rng, expected_rng);

    let placed = serde_json::to_value(sites).unwrap();
    assert!(
        engine::grant_research(
            &sim.rules,
            &mut sim.game,
            BYSTANDER,
            &ResearchKey::Civic(CivicId::NaturalHistory),
            true
        )
        .unwrap()
    );
    assert_eq!(
        serde_json::to_value(&sim.game.systems.culture.sites).unwrap(),
        placed
    );
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn later_start_materializes_fallback_from_inherited_civics() {
    let rules = Ruleset::stock();
    let game = new_game(
        &rules,
        GameConfig {
            start_era: StartEra::Information,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let state = &game.systems.culture;
    assert!(state.site_history.is_empty());
    for kind in [SiteKind::Antiquity, SiteKind::Shipwreck] {
        assert!(state.generated_site_kinds.contains(&kind));
        assert!(state.sites.values().any(|site| site.kind == kind));
    }
    assert!(
        state
            .sites
            .values()
            .all(|site| site.era <= Era::Industrial && site.civilizations.len() == 2)
    );
}

#[test]
fn actual_outpost_clear_archives_the_actor_and_survives_deferred_dispatch() {
    let mut sim = flat_match();
    add_barbarian(&mut sim);
    let plot = PlotId(101);
    npc::place_camp(&mut sim.game, plot).unwrap();
    let scout = unit(&mut sim.game, ACTOR, plot, UnitKind::Scout, 100);
    sim.game.world.era = Era::Medieval;
    sim.game.players.get_mut(ACTOR).unwrap().era = Era::Modern;
    assert!(c6_sim::tactics::clear_outpost(
        &sim.rules,
        &mut sim.game,
        scout,
        plot
    ));
    assert_eq!(sim.game.systems.culture.stock_site_history.len(), 1);
    sim.game.players.get_mut(ACTOR).unwrap().era = Era::Future;
    assert_eq!(
        sim.game.systems.culture.stock_site_history[0].1.actor_era,
        Some(Era::Modern)
    );
    assert!(!c6_sim::tactics::clear_outpost(
        &sim.rules,
        &mut sim.game,
        scout,
        plot
    ));
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(snapshot, replay.snapshot_json().unwrap());
    let mut legacy: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    legacy["game"]["systems"]["culture"]
        .as_object_mut()
        .unwrap()
        .remove("stock_site_history");
    for event in legacy["game"]["flow"]["pending_events"]
        .as_array_mut()
        .unwrap()
    {
        if let Some(clear) = event.get_mut("OutpostCleared") {
            clear
                .as_object_mut()
                .unwrap()
                .remove("archaeology_recorded");
        }
    }
    let mut restored_legacy =
        Simulator::from_snapshot_json(sim.rules.clone(), &legacy.to_string()).unwrap();
    grant_civic(&mut restored_legacy, CivicId::NaturalHistory, PlotId(100));
    grant_civic(&mut replay, CivicId::NaturalHistory, PlotId(100));
    grant_civic(&mut sim, CivicId::NaturalHistory, PlotId(100));
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    let site = observed_site(&sim, plot).unwrap();
    assert_eq!(
        observed_site(&restored_legacy, plot).unwrap().provenance,
        site.provenance
    );
    let provenance = site.provenance.unwrap();
    assert_eq!(provenance.artifact_type, ArtifactType::BarbarianOutpost);
    assert_eq!(provenance.actor.civilization, ACTOR);
    assert_eq!(provenance.actor.era, Era::Industrial);
    assert_eq!(site.era, Era::Industrial);
    assert!(provenance.target.is_none());
    assert_eq!(site.civilizations, [ACTOR]);
}
