use c6_sim::{
    MovementPoints,
    culture::{self, ArtifactType, Site, SiteHistory, SiteHistorySource, SiteKind},
    engine::{self, AttackMode, AttackTarget, Command, Simulator},
    ids::{PlayerId, PlotId, UnitId},
    model::{Era, Game, Improvement, OriginalVegetation, Player, PlayerKind, Terrain, Unit},
    npc,
    rules::Ruleset,
    setup::{GameConfig, StartEra, new_game},
    visibility,
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const BYSTANDER: PlayerId = PlayerId(2);

fn flat_match() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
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

fn unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: &str, hp: i32) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        hp,
        plot,
        movement: MovementPoints::from_whole(3),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn fight(sim: &mut Simulator, from: PlotId, to: PlotId, kind: &str, defending_wins: bool) {
    let (attack_hp, defend_hp) = if defending_wins { (1, 100) } else { (100, 1) };
    let attacker = unit(&mut sim.game, ACTOR, from, kind, attack_hp);
    let target = unit(&mut sim.game, RIVAL, to, kind, defend_hp);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        ACTOR,
        Command::Attack {
            attacker,
            target: AttackTarget::Unit(target),
            mode: AttackMode::Melee,
        },
    )
    .unwrap();
    assert!(
        !sim.game
            .units
            .contains(if defending_wins { attacker } else { target })
    );
}

fn grant_civic(sim: &mut Simulator, civic: &str, plot: PlotId) {
    let scout = unit(&mut sim.game, ACTOR, plot, "scout", 100);
    assert!(engine::grant_research(&sim.rules, &mut sim.game, ACTOR, civic, true).unwrap());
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
    sim.execute(ACTOR, action).unwrap();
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
    for plot in [PlotId(126), water] {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    sim.game.world.era = Era::Classical;
    sim.game.players.get_mut(ACTOR).unwrap().era = Era::Medieval;
    sim.game.players.get_mut(RIVAL).unwrap().era = Era::Renaissance;
    fight(&mut sim, land, PlotId(101), "warrior", true);
    sim.game.world.era = Era::Medieval;
    fight(&mut sim, PlotId(126), water, "galley", false);
    let dismissed = unit(&mut sim.game, ACTOR, disband, "warrior", 100);
    sim.execute(ACTOR, Command::DisbandUnit { unit: dismissed })
        .unwrap();
    let state = &sim.game.systems.culture;
    assert!(state.sites.is_empty());
    assert_eq!(state.site_history.len(), 2);
    for (plot, kind, era, participants, [actor_era, target_era]) in [
        (
            land,
            SiteKind::Antiquity,
            Era::Classical,
            [RIVAL, ACTOR],
            [Era::Renaissance, Era::Medieval],
        ),
        (
            water,
            SiteKind::Shipwreck,
            Era::Medieval,
            [ACTOR, RIVAL],
            [Era::Medieval, Era::Renaissance],
        ),
    ] {
        assert_eq!(
            state.site_history[&plot],
            SiteHistory {
                era,
                source: SiteHistorySource::Battle { kind, participants },
                actor_era: Some(actor_era),
                target_era: Some(target_era),
            }
        );
        assert!(observed_site(&sim, plot).is_none());
    }

    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(snapshot, replay.snapshot_json().unwrap());
    let mut old: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let old_culture = old["game"]["systems"]["culture"].as_object_mut().unwrap();
    old_culture.remove("site_history");
    old_culture.remove("generated_site_kinds");
    let mut restored_old =
        Simulator::from_snapshot_json(sim.rules.clone(), &old.to_string()).unwrap();
    assert!(restored_old.game.systems.culture.site_history.is_empty());
    grant_civic(&mut restored_old, "natural_history", PlotId(207));
    let fallback = &restored_old.game.systems.culture.sites;
    assert!(!fallback.contains_key(&land));
    assert_eq!(fallback[&PlotId(11)].civilizations, [ACTOR]);

    let mut malformed: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    malformed["game"]["systems"]["culture"]["site_history"][land.0.to_string()]["source"]["Battle"]
        ["participants"] = serde_json::json!([ACTOR, ACTOR]);
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &malformed.to_string()).is_err());

    for next in [&mut sim, &mut replay] {
        next.game.world.era = Era::Modern;
        // The losing attacker no longer provides visibility over the site.
        grant_civic(next, "natural_history", land);
        let site = observed_site(next, land).unwrap();
        assert_eq!(site.kind, SiteKind::Antiquity);
        assert_eq!(site.era, Era::Medieval);
        assert_eq!(site.civilizations, [RIVAL, ACTOR]);
        assert_eq!(site.historical_era_for(RIVAL), Some(Era::Renaissance));
        assert_eq!(site.historical_era_for(ACTOR), Some(Era::Medieval));
        assert_eq!(
            site.provenance.unwrap().artifact_type,
            ArtifactType::LandBattle
        );
        assert!(!next.game.systems.culture.site_history.contains_key(&land));
        assert!(next.game.systems.culture.site_history.contains_key(&water));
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

        grant_civic(next, "cultural_heritage", PlotId(208));
        let site = observed_site(next, water).unwrap();
        assert_eq!(site.kind, SiteKind::Shipwreck);
        assert_eq!(site.era, Era::Medieval);
        assert_eq!(site.civilizations, [ACTOR, RIVAL]);
        assert_eq!(site.historical_era_for(ACTOR), Some(Era::Medieval));
        assert_eq!(site.historical_era_for(RIVAL), Some(Era::Renaissance));
        assert_eq!(
            site.provenance.unwrap().artifact_type,
            ArtifactType::NavalBattle
        );
        assert!(next.game.systems.culture.site_history.is_empty());
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    let fresh_battle = PlotId(210);
    fight(&mut sim, PlotId(209), fresh_battle, "warrior", false);
    culture::on_round(&sim.rules, &mut sim.game);
    assert!(sim.game.systems.culture.site_history.is_empty());
    assert!(!sim.game.systems.culture.sites.contains_key(&fresh_battle));
}

#[test]
fn only_collecting_a_village_records_its_collector_and_era() {
    let mut sim = flat_match();
    sim.game.world.era = Era::Renaissance;
    sim.game.players.get_mut(ACTOR).unwrap().era = Era::Medieval;
    let plot = PlotId(101);
    let scout = unit(&mut sim.game, ACTOR, PlotId(100), "scout", 100);
    npc::place_village(&mut sim.game, plot).unwrap();
    let mut shared_reward = sim.game.clone();
    npc::grant_reward(&sim.rules, &mut shared_reward, scout, plot).unwrap();
    assert!(shared_reward.systems.culture.site_history.is_empty());
    assert!(shared_reward.systems.npc.villages.contains(&plot));

    sim.execute(
        ACTOR,
        Command::MoveUnit {
            unit: scout,
            to: plot,
        },
    )
    .unwrap();
    assert!(!sim.game.systems.npc.villages.contains(&plot));
    assert_eq!(sim.game.rng, shared_reward.rng);
    let history = sim.game.systems.culture.site_history[&plot];
    assert_eq!(history.era, Era::Renaissance);
    assert_eq!(
        history.source,
        SiteHistorySource::TribalVillage { collector: ACTOR }
    );
    assert!(observed_site(&sim, plot).is_none());

    grant_civic(&mut sim, "natural_history", PlotId(202));
    let site = observed_site(&sim, plot).unwrap();
    assert_eq!(site.era, Era::Medieval);
    assert_eq!(site.civilizations, [ACTOR]);
    assert_eq!(site.historical_era_for(ACTOR), Some(Era::Medieval));
    let provenance = site.provenance.unwrap();
    assert_eq!(provenance.artifact_type, ArtifactType::TribalVillage);
    assert!(provenance.target.is_none());
}

#[test]
fn historical_sites_fit_the_budget_and_respect_authored_and_exhausted_plots() {
    let mut sim = flat_match();
    for plot in sim.game.board.ids().collect::<Vec<_>>() {
        if plot.0 % 37 == 11 && plot.0 != 11 && plot.0 != 48 {
            sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
        }
    }
    let authored = PlotId(100);
    let depleted = PlotId(101);
    let developed = PlotId(102);
    sim.game.board.get_mut(developed).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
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
        .insert("natural_history".into());
    let mut replay = sim.game.clone();
    replay.rng.gameplay.next_u64();
    culture::on_round(&sim.rules, &mut sim.game);
    culture::on_round(&sim.rules, &mut replay);
    let state = &sim.game.systems.culture;
    assert_eq!(state.sites.len(), 3);
    assert_eq!(state.sites[&authored].civilizations, [BYSTANDER]);
    assert_eq!(state.sites[&authored].era, Era::Medieval);
    assert!(!state.sites.contains_key(&depleted));
    assert!(!state.sites.contains_key(&developed));
    assert!(
        state
            .sites
            .keys()
            .filter(|&&p| p != authored)
            .all(|p| (103..110).contains(&p.0))
    );
    assert_eq!(
        state.sites.keys().collect::<Vec<_>>(),
        replay.systems.culture.sites.keys().collect::<Vec<_>>()
    );
    assert!(state.site_history.is_empty());
    let before = sim.snapshot_json().unwrap();
    culture::on_round(&sim.rules, &mut sim.game);
    assert_eq!(before, sim.snapshot_json().unwrap());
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
            .all(|site| site.era == Era::Information && site.civilizations.len() == 1)
    );
}

#[test]
fn actual_outpost_clear_archives_the_actor_before_deferred_dispatch() {
    let mut sim = flat_match();
    let barbarian = sim.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        civilization: "barbarian".into(),
        ..Default::default()
    });
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, barbarian);
    let plot = PlotId(101);
    npc::place_camp(&mut sim.game, plot).unwrap();
    let scout = unit(&mut sim.game, ACTOR, plot, "scout", 100);
    sim.game.players.get_mut(ACTOR).unwrap().era = Era::Modern;
    assert!(c6_sim::tactics::clear_outpost(
        &sim.rules,
        &mut sim.game,
        scout,
        plot
    ));
    assert!(sim.game.systems.culture.site_history.is_empty());
    sim.game.players.get_mut(ACTOR).unwrap().era = Era::Future;
    assert!(!c6_sim::tactics::clear_outpost(
        &sim.rules,
        &mut sim.game,
        scout,
        plot
    ));
    grant_civic(&mut sim, "natural_history", PlotId(100));
    let site = observed_site(&sim, plot).unwrap();
    let provenance = site.provenance.unwrap();
    assert_eq!(provenance.artifact_type, ArtifactType::BarbarianOutpost);
    assert_eq!(provenance.actor.civilization, ACTOR);
    assert_eq!(provenance.actor.era, Era::Modern);
    assert_eq!(site.era, Era::Industrial);
    assert!(provenance.target.is_none());
    assert_eq!(site.civilizations, [ACTOR]);
}
