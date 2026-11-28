//! Independent public-reference emergency scenarios; no original-engine parity claim.
use c6_sim::model::DistrictKind;
use c6_sim::{
    MovementPoints,
    air::{self, Device, Launcher},
    congress::{self as c, ArmedKind, EmergencyCommand as E, EmergencyKind},
    content::stock_ruleset,
    diplomacy::{self as d, Alliance, AllianceKind, CasusBelli, Terms},
    engine::{AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 4,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.cities = Default::default();
    game.districts = Default::default();
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for tile in &mut game.board.plots {
        *tile = Plot::default();
    }
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.cities.clear();
        p.capital = None;
        p.capital_identity = None;
        p.visible.clear();
        p.discovered.clear();
        p.known_plots.clear();
        p.met.extend((0..5).map(PlayerId));
        p.diplomatic_favor = 1000;
        p.gold.set_cents(100_000);
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
    }
    game.turn = 15;
    game.world.era = Era::Modern;
    game.systems.congress.last_session = 1;
    game.systems.congress.last_any_session = 1;
    game.systems.npc = Default::default();
    game.systems.geography = Default::default();
    (rules, game)
}
fn city(game: &mut Game, owner: u32, plot: u32) -> CityId {
    let owner = PlayerId(owner);
    let plot = PlotId(plot);
    let id = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 4,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let p = game.players.get_mut(owner).unwrap();
    p.cities.push(id);
    p.capital.get_or_insert(id);
    if p.kind == PlayerKind::CityState {
        p.capital_identity
            .get_or_insert(c6_sim::capital::CapitalIdentity {
                first_founded_plot: plot,
                domination_city: id,
            });
    }
    let center = game.districts.insert(District {
        city: id,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    game.cities.get_mut(id).unwrap().districts.push(center);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.city = Some(id);
    tile.district = Some(center);
    id
}
fn unit(game: &mut Game, owner: u32, kind: &str, plot: u32) -> UnitId {
    let id = game.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot: PlotId(plot),
        hp: 100,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players
        .get_mut(PlayerId(owner))
        .unwrap()
        .units
        .push(id);
    id
}
fn decision(rules: &Ruleset, game: &mut Game, actor: u32, cmd: E) {
    let cmd = c::Command::Emergency(cmd);
    c::validate(rules, game, PlayerId(actor), &cmd).unwrap();
    c::apply(rules, game, PlayerId(actor), cmd);
}
fn propose(rules: &Ruleset, game: &mut Game, actor: u32, opportunity: usize) -> usize {
    decision(rules, game, actor, E::Propose { opportunity });
    let index = game.systems.congress.competitions.len();
    game.turn += 1;
    c::on_round(rules, game);
    assert!(c::open_voting(rules, game, &mut Vec::new()));
    index
}
fn vote_against(rules: &Ruleset, game: &mut Game, competition: usize) {
    let target = game.systems.congress.competitions[competition]
        .kind
        .aggressor()
        .unwrap();
    decision(
        rules,
        game,
        target.0,
        E::Respond {
            competition,
            join: false,
        },
    );
}
fn join_all(rules: &Ruleset, game: &mut Game, index: usize) {
    let invited = game.systems.congress.competitions[index].invited.clone();
    vote_against(rules, game, index);
    for &id in &invited {
        decision(
            rules,
            game,
            id.0,
            E::Vote {
                competition: index,
                approve: true,
                votes: if invited.len() == 1 { 2 } else { 1 },
            },
        );
    }
    if !game.systems.congress.competitions[index].started {
        game.turn += 1;
        c::on_round(rules, game);
    }
    assert!(game.systems.congress.competitions[index].started);
}
fn restore(rules: &Ruleset, game: Game) -> Simulator {
    let sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap()
}

fn silo_launch(game: &mut Game, device: Device, plot: u32) -> Command {
    let owner = PlayerId(0);
    let capital = game.players.get(owner).unwrap().capital.unwrap();
    let silo = PlotId(1);
    game.cities.get_mut(capital).unwrap().territory.insert(silo);
    let tile = game.board.get_mut(silo).unwrap();
    tile.owner = Some(owner);
    tile.improvement = Some(Improvement {
        kind: "missile_silo".into(),
        pillaged: false,
    });
    let arsenal = game.systems.air.arsenals.entry(owner).or_default();
    arsenal.manhattan = true;
    match device {
        Device::Nuclear => arsenal.nuclear = 1,
        Device::Thermonuclear => {
            arsenal.ivy = true;
            arsenal.thermonuclear = 1;
        }
    }
    Command::System(c6_sim::systems::SystemCommand::Air(air::Command::Launch {
        launcher: Launcher::MissileSilo(silo),
        device,
        plot: PlotId(plot),
    }))
}

#[test]
fn normal_citystate_capture_enters_external_ballots_and_liberation_awards_once() {
    let (rules, mut game) = fixture();
    city(&mut game, 0, 100);
    let captured = city(&mut game, 4, 2);
    game.cities.get_mut(captured).unwrap().hp = 1;
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .envoys
        .insert(PlayerId(4), 2);
    d::grant_envoys(&rules, &mut game, PlayerId(2), PlayerId(4), 1);
    game.players
        .get_mut(PlayerId(2))
        .unwrap()
        .envoys
        .remove(&PlayerId(4));
    let conqueror = unit(&mut game, 0, "tank", 1);
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(4)).at_war = true;
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = restore(&rules, game);
    sim.execute(
        PlayerId(0),
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker: conqueror,
            target: AttackTarget::City(captured),
        },
    )
    .unwrap();
    sim.execute(
        PlayerId(0),
        Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
            city: captured,
            disposition: c6_sim::systems::CaptureDisposition::Keep,
        }),
    )
    .unwrap();
    let opportunity = sim
        .game
        .systems
        .congress
        .opportunities
        .iter()
        .position(|o| matches!(o.kind, EmergencyKind::CityState { .. }))
        .unwrap();
    assert_eq!(
        sim.game.systems.congress.opportunities[opportunity].eligible_proposers,
        [PlayerId(1), PlayerId(2)]
    );
    // Capture clears current assignments. Both former Envoy senders can still vote.
    sim.game.players.get_mut(PlayerId(4)).unwrap().alive = false;
    for actor in [PlayerId(1), PlayerId(2)] {
        assert!(
            !sim.game
                .players
                .get(actor)
                .unwrap()
                .envoys
                .contains_key(&PlayerId(4))
        );
    }
    let index = propose(&rules, &mut sim.game, 2, opportunity);
    assert_eq!(
        sim.game.systems.congress.competitions[index].invited,
        vec![PlayerId(1), PlayerId(2)]
    );
    assert_eq!(sim.game.active_player, PlayerId(0));
    let before = serde_json::to_value(&sim.game).unwrap();
    assert!(sim.validate(PlayerId(0), &Command::EndTurn).is_err());
    // The failed admission neither answers a ballot nor consumes RNG.
    assert_eq!(before, serde_json::to_value(&sim.game).unwrap());
    join_all(&rules, &mut sim.game, index);
    assert!(query::at_war(&sim.game, PlayerId(1), PlayerId(0)));
    let liberator = unit(&mut sim.game, 1, "tank", 3);
    sim.game.active_player = PlayerId(1);
    sim.game.cities.get_mut(captured).unwrap().hp = 1;
    visibility::refresh_visibility(&rules, &mut sim.game);
    sim.execute(
        PlayerId(1),
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker: liberator,
            target: AttackTarget::City(captured),
        },
    )
    .unwrap();
    c::on_round(&rules, &mut sim.game);
    assert!(!sim.game.systems.congress.competitions[index].resolved);
    sim.execute(
        PlayerId(1),
        Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
            city: captured,
            disposition: c6_sim::systems::CaptureDisposition::Liberate,
        }),
    )
    .unwrap();
    c::on_round(&rules, &mut sim.game);
    let result = sim.game.systems.congress.emergency_results.last().unwrap();
    assert_eq!(result.kind, ArmedKind::CityState);
    assert!(result.members_won);
    assert!(result.contributors.contains(&PlayerId(1)));
    let before = sim.game.players.get(PlayerId(1)).unwrap().gold.cents();
    c::on_player_turn(&rules, &mut sim.game, PlayerId(1));
    let envoys = sim.game.players.get(PlayerId(1)).unwrap().envoys[&PlayerId(4)];
    assert_eq!(
        sim.game.players.get(PlayerId(1)).unwrap().gold.cents() - before,
        envoys as i32 * 100
    );
    let favor = sim.game.players.get(PlayerId(1)).unwrap().diplomatic_favor;
    let mut replay = restore(&rules, sim.game);
    c::on_round(&rules, &mut replay.game);
    assert_eq!(replay.game.systems.congress.emergency_results.len(), 1);
    assert_eq!(
        replay
            .game
            .players
            .get(PlayerId(1))
            .unwrap()
            .diplomatic_favor,
        favor
    );
}

#[test]
fn normal_nuclear_detonation_opens_capital_goal_and_failed_goal_changes_pressure() {
    let (rules, mut game) = fixture();
    let capital = city(&mut game, 0, 0);
    city(&mut game, 1, 5);
    city(&mut game, 2, 10);
    unit(&mut game, 0, "scout", 3);
    let cmd = silo_launch(&mut game, Device::Nuclear, 5);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = restore(&rules, game);
    sim.execute(PlayerId(0), cmd).unwrap();
    let mut game = sim.game;
    assert!(
        matches!(game.systems.congress.opportunities[0].kind, EmergencyKind::Nuclear { city, .. } if city == capital)
    );
    let index = propose(&rules, &mut game, 1, 0);
    join_all(&rules, &mut game, index);
    assert_eq!(
        game.systems.congress.competitions[index].deadline - game.turn,
        60
    );
    assert_eq!(c::emergency_city_loyalty(&game, capital), 20);
    assert_eq!(
        c::emergency_combat_bonus(&game, PlayerId(1), PlayerId(0)),
        2
    );
    let other = game.players.get(PlayerId(2)).unwrap().capital.unwrap();
    let before = d::citizen_pressure(&rules, &game, other)[&PlayerId(1)];
    game.turn = game.systems.congress.competitions[index].deadline;
    assert_eq!(c::emergency_city_loyalty(&game, capital), 0);
    c::on_round(&rules, &mut game);
    assert!(!game.systems.congress.emergency_results[0].members_won);
    assert_eq!(
        d::citizen_pressure(&rules, &game, other)[&PlayerId(1)],
        before - 256
    );
    air::on_round(&rules, &mut game);
    let mut sim = restore(&rules, game);
    let rng = sim.game.rng.clone();
    c::on_round(&rules, &mut sim.game);
    assert_eq!(sim.game.rng, rng);
    assert_eq!(sim.game.systems.congress.emergency_results.len(), 1);
}

#[test]
fn nuclear_blast_prioritizes_city_owners_and_offers_one_emergency() {
    let (rules, mut game) = fixture();
    let capital = city(&mut game, 0, 0);
    let first_city = city(&mut game, 3, 4);
    let second_city = city(&mut game, 2, 8);
    let blast_unit = unit(&mut game, 1, "warrior", 6);
    unit(&mut game, 0, "scout", 5);
    let cmd = silo_launch(&mut game, Device::Thermonuclear, 6);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = restore(&rules, game);
    sim.execute(PlayerId(0), cmd).unwrap();

    let game = &sim.game;
    assert!(!game.units.contains(blast_unit));
    for id in [first_city, second_city] {
        assert_eq!(game.cities.get(id).unwrap().hp, 0);
    }
    let congress = &game.systems.congress;
    assert!(congress.competitions.is_empty());
    assert_eq!(congress.opportunities.len(), 1);
    let opportunity = &congress.opportunities[0];
    assert_eq!(
        opportunity.kind,
        EmergencyKind::Nuclear {
            victim: PlayerId(2),
            aggressor: PlayerId(0),
            city: capital,
        }
    );
    assert_eq!(
        opportunity.eligible_proposers,
        vec![PlayerId(1), PlayerId(2), PlayerId(3)]
    );
}

#[test]
fn nuclear_blast_without_a_foreign_city_opens_no_emergency() {
    for (foreign_unit, own_city) in [(false, false), (true, false), (false, true)] {
        let (rules, mut game) = fixture();
        city(&mut game, 0, 0);
        let victim = foreign_unit.then(|| unit(&mut game, 1, "warrior", 3));
        let friendly_city = own_city.then(|| city(&mut game, 0, 4));
        let cmd = silo_launch(&mut game, Device::Nuclear, 3);
        visibility::refresh_visibility(&rules, &mut game);
        let mut sim = restore(&rules, game);
        sim.execute(PlayerId(0), cmd).unwrap();

        let game = &sim.game;
        assert_eq!(game.systems.air.detonations, 1);
        assert!(air::fallout_at(game, PlotId(3)));
        assert!(game.systems.congress.opportunities.is_empty());
        if let Some(id) = victim {
            assert!(!game.units.contains(id));
            assert!(query::at_war(game, PlayerId(0), PlayerId(1)));
        }
        if let Some(id) = friendly_city {
            assert_eq!(game.cities.get(id).unwrap().hp, 0);
        }
    }
}

#[test]
fn nuclear_interception_over_a_foreign_city_opens_no_emergency() {
    let (rules, mut game) = fixture();
    city(&mut game, 0, 0);
    let target = city(&mut game, 1, 3);
    unit(&mut game, 1, "mobile_sam", 3);
    let cmd = silo_launch(&mut game, Device::Nuclear, 3);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = restore(&rules, game);
    sim.execute(PlayerId(0), cmd).unwrap();

    let game = &sim.game;
    assert_eq!(game.systems.air.arsenals[&PlayerId(0)].nuclear, 0);
    assert_eq!(game.systems.air.detonations, 0);
    assert_eq!(game.cities.get(target).unwrap().hp, 200);
    assert!(!air::fallout_at(game, PlotId(3)));
    assert!(!query::at_war(game, PlayerId(0), PlayerId(1)));
    assert!(game.systems.congress.opportunities.is_empty());
}

#[test]
fn former_high_level_ally_war_creates_betrayal_and_enrollment_severs_target_treaties() {
    let (rules, mut game) = fixture();
    let capital = city(&mut game, 0, 0);
    city(&mut game, 1, 10);
    game.systems.diplomacy.alliances.insert(
        Diplomacy::key(PlayerId(0), PlayerId(1)),
        Alliance {
            a: PlayerId(0),
            b: PlayerId(1),
            kind: AllianceKind::Military,
            experience: 8000,
            until: game.turn,
            boost_elapsed: 0,
        },
    );
    d::apply_checked(
        &rules,
        &mut game,
        PlayerId(0),
        d::Command::DeclareWar {
            target: PlayerId(1),
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();
    assert!(
        matches!(game.systems.congress.opportunities[0].kind, EmergencyKind::Betrayal { city, .. } if city == capital)
    );
    // Betrayal uniquely allows a current friend/ally of the target to join.
    game.diplomacy
        .relation_mut(PlayerId(0), PlayerId(2))
        .friendship = true;
    let index = propose(&rules, &mut game, 1, 0);
    assert!(
        game.systems.congress.competitions[index]
            .invited
            .contains(&PlayerId(2))
    );
    join_all(&rules, &mut game, index);
    assert!(
        !game
            .diplomacy
            .relation(PlayerId(0), PlayerId(2))
            .unwrap()
            .friendship
    );
    assert!(query::at_war(&game, PlayerId(0), PlayerId(2)));
    assert_eq!(
        c::emergency_combat_bonus(&game, PlayerId(0), PlayerId(2)),
        -3
    );
    assert_eq!(
        c::emergency_trade_production(&game, PlayerId(1), PlayerId(2)),
        200
    );
    let peace = Terms {
        peace: true,
        ..Default::default()
    };
    assert!(
        d::validate(
            &rules,
            &game,
            PlayerId(1),
            &d::Command::Propose {
                target: PlayerId(0),
                give: peace.clone(),
                receive: peace,
                duration: 30
            }
        )
        .is_err()
    );
    assert!(
        d::validate(
            &rules,
            &game,
            PlayerId(1),
            &d::Command::DeclareWar {
                target: PlayerId(2),
                casus_belli: CasusBelli::Surprise
            }
        )
        .is_err()
    );
    game.turn = game.systems.congress.competitions[index].deadline;
    c::on_round(&rules, &mut game);
    assert_eq!(
        c::emergency_weariness_percent(&game, PlayerId(0), PlayerId(1)),
        -50
    );
    assert_eq!(
        c::emergency_trade_production(&game, PlayerId(1), PlayerId(2)),
        0
    );
    assert!(
        !game
            .diplomacy
            .relation(PlayerId(1), PlayerId(2))
            .unwrap()
            .open_borders
    );
}

fn nuclear_opportunity(game: &mut Game) {
    let hit = city(game, 1, 250);
    c::nuclear_used(game, PlayerId(0), &[hit], &[PlayerId(1)].into());
}

fn armed(rules: &Ruleset, game: &mut Game, nuclear: bool, members: &[u32]) -> usize {
    if nuclear {
        nuclear_opportunity(game);
    } else {
        c::war_declared(game, PlayerId(1), PlayerId(0), 2);
    }
    let opportunity = game.systems.congress.opportunities.len() - 1;
    let index = propose(rules, game, 1, opportunity);
    let invited = game.systems.congress.competitions[index].invited.clone();
    vote_against(rules, game, index);
    let additional_support = members.len() * 2 <= invited.len() + 1;
    for id in invited {
        let approve = members.contains(&id.0);
        decision(
            rules,
            game,
            id.0,
            E::Vote {
                competition: index,
                approve,
                votes: if approve && additional_support { 2 } else { 1 },
            },
        );
    }
    assert!(game.systems.congress.competitions[index].started);
    index
}

#[test]
fn emergency_members_cannot_declare_war_on_each_other_until_the_deadline() {
    let (rules, mut game) = fixture();
    city(&mut game, 0, 200);
    let actor = PlayerId(1);
    let target = PlayerId(2);
    let index = armed(&rules, &mut game, true, &[actor.0, target.0]);
    let deadline = game.systems.congress.competitions[index].deadline;
    game.turn = deadline - 1;
    game.active_player = actor;
    let mut sim = restore(&rules, game);
    let declaration = |target| d::Command::DeclareWar {
        target,
        casus_belli: CasusBelli::Surprise,
    };
    let direct = declaration(target);
    let command = Command::System(SystemCommand::Diplomacy(direct.clone()));
    let legacy = Command::System(SystemCommand::DeclareWar { target });
    let outsider = Command::System(SystemCommand::Diplomacy(declaration(PlayerId(3))));
    let allows = |sim: &Simulator, command| sim.player_view().unwrap().allows(command).unwrap();

    assert!(c::emergency_peace_locked(&sim.game, actor, target));
    assert!(!allows(&sim, &command));
    assert!(allows(&sim, &outsider));
    sim.validate(actor, &outsider).unwrap();
    let before = sim.snapshot_json().unwrap();
    let error = sim.execute(actor, command.clone()).unwrap_err();
    assert!(matches!(error, c6_sim::engine::Error::Invalid(message)
        if message == "war declaration blocked by contact or treaty"));
    assert!(sim.execute(actor, legacy.clone()).is_err());
    assert!(d::apply_checked(&sim.rules, &mut sim.game, actor, direct.clone()).is_err());
    assert_eq!(
        d::apply(&sim.rules, &mut sim.game, actor, direct),
        ["war declaration rejected: war declaration blocked by contact or treaty"]
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);

    sim.game.turn = deadline;
    assert!(allows(&sim, &command));
    sim.validate(actor, &legacy).unwrap();
    sim.execute(actor, command).unwrap();
    assert!(query::at_war(&sim.game, actor, target));
}

#[test]
fn shared_sight_is_fresh_nontransitive_redacted_and_uses_partner_detectors() {
    let (rules, mut game) = fixture();
    city(&mut game, 0, 200);
    unit(&mut game, 1, "warrior", 0);
    unit(&mut game, 2, "destroyer", 12);
    unit(&mut game, 3, "warrior", 24);
    let hidden = unit(&mut game, 0, "submarine", 13);
    for plot in [12, 13] {
        game.board.get_mut(PlotId(plot)).unwrap().terrain = Terrain::Coast;
    }
    game.board.get_mut(PlotId(12)).unwrap().resource = Some("uranium".into());
    game.players
        .get_mut(PlayerId(2))
        .unwrap()
        .technologies
        .insert("combined_arms".into());
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .civics
        .insert("early_empire".into());
    let first = armed(&rules, &mut game, true, &[1, 2]);
    assert!(d::has_open_borders(&rules, &game, PlayerId(1), PlayerId(2)));
    armed(&rules, &mut game, false, &[2, 3]);
    let rng = game.rng.clone();
    visibility::refresh_visibility(&rules, &mut game);
    assert!(
        game.players
            .get(PlayerId(1))
            .unwrap()
            .visible
            .contains(&PlotId(12))
    );
    assert!(
        !game
            .players
            .get(PlayerId(1))
            .unwrap()
            .visible
            .contains(&PlotId(24))
    );
    assert!(
        game.players
            .get(PlayerId(2))
            .unwrap()
            .visible
            .contains(&PlotId(24))
    );
    assert!(visibility::unit_visible(&rules, &game, PlayerId(1), hidden));
    assert_eq!(
        game.players.get(PlayerId(1)).unwrap().known_plots[&PlotId(12)].resource,
        None
    );
    assert_eq!(
        game.players.get(PlayerId(2)).unwrap().known_plots[&PlotId(12)]
            .resource
            .as_deref(),
        Some("uranium")
    );
    assert_eq!(game.rng, rng);
    let mut sim = restore(&rules, game);
    sim.game.turn = sim.game.systems.congress.competitions[first].deadline;
    visibility::refresh_visibility(&rules, &mut sim.game);
    assert!(
        !sim.game
            .players
            .get(PlayerId(1))
            .unwrap()
            .visible
            .contains(&PlotId(12))
    );
    assert!(!visibility::unit_visible(
        &rules,
        &sim.game,
        PlayerId(1),
        hidden
    ));
    assert!(!d::has_open_borders(
        &rules,
        &sim.game,
        PlayerId(1),
        PlayerId(2)
    ));
    assert!(
        sim.game
            .players
            .get(PlayerId(2))
            .unwrap()
            .visible
            .contains(&PlotId(24))
    );
}

#[test]
fn contextual_movement_budget_is_preserved_across_boundaries_and_snapshot() {
    let (rules, mut game) = fixture();
    city(&mut game, 0, 200);
    let index = armed(&rules, &mut game, false, &[1, 2, 3]);
    assert!(game.systems.congress.competitions[index].started);
    let u = unit(&mut game, 1, "warrior", 1);
    game.units.get_mut(u).unwrap().movement = MovementPoints::from_whole(3);
    game.units.get_mut(u).unwrap().movement_start = Some(MovementPoints::from_whole(3));
    for plot in [2, 3] {
        game.board.get_mut(PlotId(plot)).unwrap().owner = Some(PlayerId(0));
    }
    game.active_player = PlayerId(1);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = restore(&rules, game);
    let base = query::unit_stats(&rules, &sim.game, u).unwrap().movement;
    sim.execute(
        PlayerId(1),
        Command::MoveUnit {
            unit: u,
            to: PlotId(2),
        },
    )
    .unwrap();
    assert_eq!(
        sim.game.units.get(u).unwrap().movement,
        MovementPoints::from_whole(3)
    );
    assert_eq!(
        query::unit_stats(&rules, &sim.game, u).unwrap().movement,
        base.with_whole_bonus(1)
    );
    let json = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    for state in [&mut sim, &mut replay] {
        state
            .execute(
                PlayerId(1),
                Command::MoveUnit {
                    unit: u,
                    to: PlotId(3),
                },
            )
            .unwrap();
        state
            .execute(
                PlayerId(1),
                Command::MoveUnit {
                    unit: u,
                    to: PlotId(4),
                },
            )
            .unwrap();
        assert_eq!(
            state.game.units.get(u).unwrap().movement,
            MovementPoints::ZERO
        );
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn nuclear_capital_capture_requires_external_disposition_and_rewards_contributors() {
    let (rules, mut game) = fixture();
    let capital = city(&mut game, 0, 2);
    city(&mut game, 0, 200);
    let index = armed(&rules, &mut game, true, &[1, 2, 3]);
    let attacker = unit(&mut game, 1, "tank", 1);
    game.cities.get_mut(capital).unwrap().hp = 1;
    game.active_player = PlayerId(1);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = restore(&rules, game);
    sim.execute(
        PlayerId(1),
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker,
            target: AttackTarget::City(capital),
        },
    )
    .unwrap();
    c::on_round(&rules, &mut sim.game);
    assert!(!sim.game.systems.congress.competitions[index].resolved);
    sim.execute(
        PlayerId(1),
        Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
            city: capital,
            disposition: c6_sim::systems::CaptureDisposition::Keep,
        }),
    )
    .unwrap();
    c::on_round(&rules, &mut sim.game);
    assert!(sim.game.systems.congress.emergency_results[0].members_won);
    assert_eq!(
        c::emergency_combat_bonus(&sim.game, PlayerId(0), PlayerId(1)),
        -3
    );
    assert_eq!(
        c::emergency_combat_bonus(&sim.game, PlayerId(0), PlayerId(2)),
        0
    );
    assert_eq!(c::emergency_city_loyalty(&sim.game, capital), 0);
}

#[test]
fn eliminated_invitee_does_not_block_or_supply_tie_break_and_dead_contributor_is_not_paid() {
    let (rules, mut game) = fixture();
    city(&mut game, 0, 200);
    nuclear_opportunity(&mut game);
    let index = propose(&rules, &mut game, 1, 0);
    vote_against(&rules, &mut game, index);
    decision(
        &rules,
        &mut game,
        3,
        E::Vote {
            competition: index,
            approve: true,
            votes: 2,
        },
    );
    game.players.get_mut(PlayerId(3)).unwrap().alive = false;
    decision(
        &rules,
        &mut game,
        1,
        E::Respond {
            competition: index,
            join: true,
        },
    );
    decision(
        &rules,
        &mut game,
        2,
        E::Respond {
            competition: index,
            join: false,
        },
    );
    assert!(game.systems.congress.competitions[index].resolved);
    assert!(!game.systems.congress.competitions[index].started);
    assert!(game.systems.congress.emergency_results.is_empty());
    let (rules, mut game) = fixture();
    let capital = city(&mut game, 0, 200);
    let index = armed(&rules, &mut game, false, &[1, 2, 3]);
    c::record_emergency_contribution(&mut game, PlayerId(2), PlayerId(0), 5);
    let favor = game.players.get(PlayerId(2)).unwrap().diplomatic_favor;
    game.players.get_mut(PlayerId(2)).unwrap().alive = false;
    c6_sim::engine::transfer_city(&rules, &mut game, capital, PlayerId(1)).unwrap();
    c::on_round(&rules, &mut game);
    assert!(game.systems.congress.competitions[index].resolved);
    assert!(
        !game.systems.congress.emergency_results[0]
            .contributors
            .contains(&PlayerId(2))
    );
    assert_eq!(
        game.players.get(PlayerId(2)).unwrap().diplomatic_favor,
        favor
    );
}

#[test]
fn stale_proposal_and_duplicate_response_rejections_preserve_serialized_state() {
    let (rules, mut game) = fixture();
    let capital = city(&mut game, 0, 200);
    nuclear_opportunity(&mut game);
    c6_sim::engine::transfer_city(&rules, &mut game, capital, PlayerId(2)).unwrap();
    let before = serde_json::to_string(&game).unwrap();
    assert!(
        c::validate(
            &rules,
            &game,
            PlayerId(1),
            &c::Command::Emergency(E::Propose { opportunity: 0 })
        )
        .is_err()
    );
    assert_eq!(before, serde_json::to_string(&game).unwrap());
    c6_sim::engine::transfer_city(&rules, &mut game, capital, PlayerId(0)).unwrap();
    let index = propose(&rules, &mut game, 1, 0);
    decision(
        &rules,
        &mut game,
        1,
        E::Respond {
            competition: index,
            join: true,
        },
    );
    let before = serde_json::to_string(&game).unwrap();
    assert!(
        c::validate(
            &rules,
            &game,
            PlayerId(1),
            &c::Command::Emergency(E::Respond {
                competition: index,
                join: false
            })
        )
        .is_err()
    );
    assert_eq!(before, serde_json::to_string(&game).unwrap());
    let _ = restore(&rules, game);
}

fn route(
    game: &mut Game,
    owner: u32,
    origin: CityId,
    destination: CityId,
) -> c6_sim::trade::TradeRoute {
    let plot = game.cities.get(origin).unwrap().plot;
    let trader = unit(game, owner, "trader", plot.0);
    c6_sim::trade::TradeRoute {
        path_domains: Vec::new(),
        owner: PlayerId(owner),
        origin,
        destination,
        trader,
        path: vec![plot],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    }
}

#[test]
fn betrayal_routes_cancel_without_destroying_traders_and_production_and_weariness_are_consumed() {
    let (rules, mut game) = fixture();
    let target = city(&mut game, 0, 200);
    let home = city(&mut game, 1, 10);
    let partner = city(&mut game, 2, 20);
    let hostile = route(&mut game, 1, home, target);
    let trader = hostile.trader;
    game.trade_routes.insert(hostile);
    let friendly = route(&mut game, 1, home, partner);
    let before = c6_sim::trade::route_yields(&rules, &game, &friendly);
    let index = armed(&rules, &mut game, false, &[1, 2, 3]);
    assert!(game.trade_routes.is_empty());
    assert!(game.units.contains(trader));
    assert_eq!(
        game.units.get(trader).unwrap().plot,
        game.cities.get(home).unwrap().plot
    );
    assert_eq!(
        c6_sim::trade::route_yields(&rules, &game, &friendly).production - before.production,
        200
    );
    game.turn = game.systems.congress.competitions[index].deadline;
    c::on_round(&rules, &mut game);
    assert_eq!(
        c6_sim::trade::route_yields(&rules, &game, &friendly).production,
        before.production
    );
    let mut without = game.clone();
    without.systems.congress.emergency_results.clear();
    d::record_combat(&rules, &mut game, PlayerId(0), PlayerId(1), true, false);
    d::record_combat(&rules, &mut without, PlayerId(0), PlayerId(1), true, false);
    assert_eq!(
        game.systems.diplomacy.weariness[&PlayerId(0)] * 2,
        without.systems.diplomacy.weariness[&PlayerId(0)]
    );
}

#[test]
fn failed_citystate_trade_reward_applies_only_to_routes_to_the_occupied_city() {
    let (rules, mut game) = fixture();
    game.world.victory_conditions = VictoryConditions::from_enabled([VictoryKind::Diplomacy]);
    let home = city(&mut game, 0, 100);
    let occupied = city(&mut game, 4, 2);
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .envoys
        .insert(PlayerId(4), 1);
    game.players
        .get_mut(PlayerId(2))
        .unwrap()
        .envoys
        .insert(PlayerId(4), 1);
    c6_sim::engine::transfer_city(&rules, &mut game, occupied, PlayerId(0)).unwrap();
    game.cities
        .get_mut(occupied)
        .unwrap()
        .owner_before_occupation = Some(PlayerId(4));
    c::city_captured(&rules, &mut game, occupied, PlayerId(4), PlayerId(0));
    let index = propose(&rules, &mut game, 1, 0);
    join_all(&rules, &mut game, index);
    let destination_route = route(&mut game, 0, home, occupied);
    let other = city(&mut game, 0, 50);
    let unrelated_route = route(&mut game, 0, home, other);
    let before = c6_sim::trade::route_yields(&rules, &game, &destination_route);
    let unrelated_before = c6_sim::trade::route_yields(&rules, &game, &unrelated_route);
    game.turn = game.systems.congress.competitions[index].deadline;
    c::on_round(&rules, &mut game);
    assert_eq!(
        c6_sim::trade::route_yields(&rules, &game, &destination_route).gold - before.gold,
        200
    );
    assert_eq!(
        c6_sim::trade::route_yields(&rules, &game, &unrelated_route),
        unrelated_before
    );
    let mut sim = restore(&rules, game);
    let favor = sim.game.players.get(PlayerId(0)).unwrap().diplomatic_favor;
    c::on_round(&rules, &mut sim.game);
    assert_eq!(
        sim.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        favor
    );
}

#[test]
fn military_healing_prize_reaches_round_recovery_in_target_territory() {
    let (rules, mut game) = fixture();
    let liberated = city(&mut game, 1, 10);
    city(&mut game, 0, 200);
    city(&mut game, 1, 50);
    city(&mut game, 2, 70);
    let continent = c6_sim::geography::ContinentId(0);
    game.systems
        .geography
        .continent_names
        .insert(continent, "Pangaea".into());
    for plot in [PlotId(10), PlotId(50), PlotId(70)] {
        game.systems.geography.continents.insert(plot, continent);
    }
    c6_sim::engine::transfer_city(&rules, &mut game, liberated, PlayerId(0)).unwrap();
    game.cities
        .get_mut(liberated)
        .unwrap()
        .owner_before_occupation = Some(PlayerId(1));
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .diplomatic_victory_points = 1;
    c::city_captured(&rules, &mut game, liberated, PlayerId(1), PlayerId(0));
    let index = propose(&rules, &mut game, 1, 0);
    join_all(&rules, &mut game, index);
    c::record_emergency_contribution(&mut game, PlayerId(1), PlayerId(0), 5);
    c6_sim::engine::transfer_city(&rules, &mut game, liberated, PlayerId(1)).unwrap();
    c::on_round(&rules, &mut game);
    let u = unit(&mut game, 1, "warrior", 2);
    game.units.get_mut(u).unwrap().hp = 40;
    game.units.get_mut(u).unwrap().fortified = true;
    game.board.get_mut(PlotId(2)).unwrap().owner = Some(PlayerId(0));
    let last = game
        .players
        .iter()
        .filter(|(_, p)| p.alive)
        .last()
        .unwrap()
        .0;
    game.active_player = last;
    let cities: Vec<_> = game.cities.ids().collect();
    for city in cities {
        c6_sim::production::select(&rules, &mut game, city, Production::Unit("warrior".into()))
            .unwrap();
    }
    let mut sim = restore(&rules, game);
    let mut without =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    without.game.systems.congress.emergency_results.clear();
    sim.execute(last, Command::EndTurn).unwrap();
    without.execute(last, Command::EndTurn).unwrap();
    assert_eq!(
        sim.game.units.get(u).unwrap().hp - without.game.units.get(u).unwrap().hp,
        5
    );
}

#[test]
fn actual_unit_kill_contributes_and_overlapping_coalition_borders_restore_original_value() {
    let (rules, mut game) = fixture();
    city(&mut game, 0, 200);
    let first = armed(&rules, &mut game, true, &[1, 2, 3]);
    let second = armed(&rules, &mut game, false, &[1, 2, 3]);
    let attacker = unit(&mut game, 1, "tank", 1);
    let victim = unit(&mut game, 0, "warrior", 2);
    game.units.get_mut(victim).unwrap().hp = 1;
    game.active_player = PlayerId(1);
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = restore(&rules, game);
    sim.execute(
        PlayerId(1),
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker,
            target: AttackTarget::Unit(victim),
        },
    )
    .unwrap();
    assert_eq!(
        sim.game.systems.congress.competitions[first].scores[&PlayerId(1)],
        5000
    );
    assert_eq!(
        sim.game.systems.congress.competitions[second].scores[&PlayerId(1)],
        5000
    );
    sim.game.turn = sim.game.systems.congress.competitions[first].deadline;
    c::on_round(&rules, &mut sim.game);
    assert!(
        sim.game
            .diplomacy
            .relation(PlayerId(1), PlayerId(2))
            .unwrap()
            .open_borders
    );
    sim.game.turn = sim.game.systems.congress.competitions[second].deadline;
    c::on_round(&rules, &mut sim.game);
    assert!(
        !sim.game
            .diplomacy
            .relation(PlayerId(1), PlayerId(2))
            .unwrap()
            .open_borders
    );
}

#[test]
fn emergency_movement_adjusts_before_cost_and_respects_zone_of_control() {
    for (wooded_hill, river, zoc, partial, paired) in [
        (true, false, false, false, false), // Exactly exhaust newly available three MP.
        (true, true, false, false, false),  // Full-budget exception pays all on five-MP step.
        (false, false, true, false, false), // Mandatory zone-of-control stop.
        (true, false, false, true, false),  // Spent movement cannot use full-budget exception.
        (true, false, false, false, true),
        (false, false, true, false, true),
        (true, false, false, true, true),
    ] {
        let (rules, mut game) = fixture();
        city(&mut game, 0, 200);
        armed(&rules, &mut game, false, &[1, 2, 3]);
        let own = unit(&mut game, 1, "warrior", 1);
        game.units.get_mut(own).unwrap().movement_start = Some(MovementPoints::from_whole(2));
        let peer = paired.then(|| unit(&mut game, 1, "builder", 1));
        if let Some(peer) = peer {
            game.units.get_mut(peer).unwrap().movement_start = Some(MovementPoints::from_whole(2));
            let command = c6_sim::tactics::Command::LinkEscort {
                military: own,
                civilian: peer,
            };
            c6_sim::tactics::validate(&rules, &game, PlayerId(1), &command).unwrap();
            c6_sim::tactics::apply(&rules, &mut game, PlayerId(1), command);
        }
        if partial {
            let id = peer.unwrap_or(own);
            game.units.get_mut(id).unwrap().movement = MovementPoints::ONE;
        }
        let tile = game.board.get_mut(PlotId(2)).unwrap();
        tile.owner = Some(PlayerId(0));
        tile.hills = wooded_hill;
        tile.feature = wooded_hill.then_some(Feature::Woods);
        if river {
            game.board.set_river(PlotId(1), PlotId(2), true);
        }
        if zoc {
            unit(&mut game, 0, "warrior", 3);
        }
        game.active_player = PlayerId(1);
        visibility::refresh_visibility(&rules, &mut game);
        let mut sim = restore(&rules, game);
        let view = sim.player_view().unwrap();
        let affordable = view.move_unit_affordability(own, PlotId(2));
        assert_eq!(
            affordable,
            if partial {
                query::movement::Affordability::Unaffordable
            } else {
                query::movement::Affordability::Affordable
            }
        );
        let command = Command::MoveUnit {
            unit: own,
            to: PlotId(2),
        };
        if partial {
            let before = sim.snapshot_json().unwrap();
            assert!(sim.execute(PlayerId(1), command).is_err());
            assert_eq!(sim.snapshot_json().unwrap(), before);
        } else {
            sim.execute(PlayerId(1), command).unwrap();
            for id in std::iter::once(own).chain(peer) {
                assert_eq!(
                    sim.game.units.get(id).unwrap().movement,
                    if zoc {
                        MovementPoints::from_whole(2)
                    } else {
                        MovementPoints::ZERO
                    }
                );
                assert_eq!(
                    sim.game.units.get(id).unwrap().movement_start,
                    Some(MovementPoints::from_whole(3))
                );
                assert_eq!(sim.game.units.get(id).unwrap().plot, PlotId(2));
            }
            if zoc {
                let retreat = Command::MoveUnit {
                    unit: own,
                    to: PlotId(1),
                };
                assert!(sim.validate(PlayerId(1), &retreat).is_err());
            }
            let _ = restore(&rules, sim.game);
        }
    }
}

#[test]
fn announced_emergency_hides_pending_members_and_a_failed_step_preserves_movement() {
    let (rules, mut game) = fixture();
    city(&mut game, 0, 200);
    nuclear_opportunity(&mut game);
    let index = propose(&rules, &mut game, 1, 0);
    vote_against(&rules, &mut game, index);
    decision(
        &rules,
        &mut game,
        1,
        E::Respond {
            competition: index,
            join: true,
        },
    );
    let mut sim = restore(&rules, game);
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), PlayerId(2));
    let pending = view.congress_emergencies().next().unwrap();
    assert!(!pending.started);
    assert!(pending.members.is_empty());
    assert!(pending.scores.is_empty());
    for actor in [PlayerId(2), PlayerId(3)] {
        let ballot = Command::System(SystemCommand::Congress(c::Command::Emergency(E::Respond {
            competition: index,
            join: true,
        })));
        let view = sim.player_view().unwrap();
        assert_eq!(view.player(), actor);
        assert!(view.allows(&ballot).unwrap());
        sim.execute(actor, ballot).unwrap();
    }
    let view = sim.player_view().unwrap();
    let running = view.congress_emergencies().next().unwrap();
    assert!(running.started);
    assert!(running.members.contains(&PlayerId(1)));
    assert_eq!(
        running.deadline,
        sim.game.systems.congress.competitions[index].deadline
    );
    let mut game = sim.game;
    let own = unit(&mut game, 1, "warrior", 1);
    // The failed attempt must preserve its budget and skip the destination grant.
    game.board.get_mut(PlotId(2)).unwrap().terrain = Terrain::Mountain;
    game.board.get_mut(PlotId(2)).unwrap().owner = Some(PlayerId(0));
    game.active_player = PlayerId(1);
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .visible
        .remove(&PlotId(2));
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .known_plots
        .remove(&PlotId(2));
    let mut sim = restore(&rules, game);
    sim.execute(
        PlayerId(1),
        Command::MoveUnit {
            unit: own,
            to: PlotId(2),
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(own).unwrap().plot, PlotId(1));
    assert_eq!(
        sim.game.units.get(own).unwrap().movement,
        MovementPoints::from_whole(2)
    );
}

#[test]
fn coalition_lifecycle_adjusts_existing_local_grants_and_expiry_revokes_each_overlap_once() {
    for (expire_before_exit, exhausted) in [(false, false), (true, false), (true, true)] {
        let (rules, mut game) = fixture();
        city(&mut game, 0, 200);
        let own = unit(&mut game, 1, "warrior", 2);
        game.board.get_mut(PlotId(2)).unwrap().owner = Some(PlayerId(0));
        game.units.get_mut(own).unwrap().movement_start = Some(MovementPoints::from_whole(2));
        if exhausted {
            game.units.get_mut(own).unwrap().movement = MovementPoints::ZERO;
        }
        let first = armed(&rules, &mut game, true, &[1, 2, 3]);
        assert_eq!(
            game.units.get(own).unwrap().movement_start,
            Some(MovementPoints::from_whole(3))
        );
        assert_eq!(
            game.units.get(own).unwrap().movement,
            MovementPoints::from_whole(if exhausted { 1 } else { 3 })
        );
        if expire_before_exit {
            let second = armed(&rules, &mut game, false, &[1, 2, 3]);
            assert_eq!(
                game.units.get(own).unwrap().movement_start,
                Some(MovementPoints::from_whole(4))
            );
            if exhausted {
                game.units.get_mut(own).unwrap().movement = MovementPoints::ZERO;
            }
            game.turn = game.systems.congress.competitions[first].deadline;
            c::on_round(&rules, &mut game);
            assert_eq!(
                game.units.get(own).unwrap().movement_start,
                Some(MovementPoints::from_whole(3))
            );
            let unchanged = game.units.get(own).unwrap().movement;
            c::on_round(&rules, &mut game);
            assert_eq!(game.units.get(own).unwrap().movement, unchanged);
            game.turn = game.systems.congress.competitions[second].deadline;
            c::on_round(&rules, &mut game);
            assert_eq!(
                game.units.get(own).unwrap().movement_start,
                Some(MovementPoints::from_whole(2))
            );
        }
        game.active_player = PlayerId(1);
        visibility::refresh_visibility(&rules, &mut game);
        let mut sim = restore(&rules, game);
        if exhausted {
            assert_eq!(
                sim.game.units.get(own).unwrap().movement,
                MovementPoints::ZERO
            );
            assert!(
                sim.execute(
                    PlayerId(1),
                    Command::MoveUnit {
                        unit: own,
                        to: PlotId(3)
                    }
                )
                .is_err()
            );
        } else {
            sim.execute(
                PlayerId(1),
                Command::MoveUnit {
                    unit: own,
                    to: PlotId(3),
                },
            )
            .unwrap();
            assert_eq!(
                sim.game.units.get(own).unwrap().movement,
                MovementPoints::ONE
            );
            assert_eq!(
                sim.game.units.get(own).unwrap().movement_start,
                Some(MovementPoints::from_whole(2))
            );
        }
    }
}

#[test]
fn stationary_units_follow_capture_claim_and_raze_owner_changes_without_reviving_stops() {
    for stopped in [false, true] {
        let (rules, mut game) = fixture();
        let capital = city(&mut game, 0, 4);
        game.cities.get_mut(capital).unwrap().founder = PlayerId(2);
        let captured = city(&mut game, 0, 2);
        city(&mut game, 0, 200);
        game.cities
            .get_mut(captured)
            .unwrap()
            .territory
            .insert(PlotId(3));
        game.board.get_mut(PlotId(3)).unwrap().owner = Some(PlayerId(0));
        let own = unit(&mut game, 1, "warrior", 3);
        game.units.get_mut(own).unwrap().movement_start = Some(MovementPoints::from_whole(2));
        armed(&rules, &mut game, true, &[1, 2, 3]);
        assert_eq!(
            game.units.get(own).unwrap().movement,
            MovementPoints::from_whole(3)
        );
        c6_sim::engine::transfer_city(&rules, &mut game, captured, PlayerId(1)).unwrap();
        assert_eq!(
            game.units.get(own).unwrap().movement,
            MovementPoints::from_whole(2)
        );
        assert_eq!(
            game.units.get(own).unwrap().movement_start,
            Some(MovementPoints::from_whole(2))
        );
        if stopped {
            game.units.get_mut(own).unwrap().movement = MovementPoints::ZERO;
        }
        game.systems.congress.active.push(c::Enactment {
            resolution: c::Resolution::BorderControl,
            side: c::Side::A,
            target: c::Target::Player(PlayerId(0)),
            expires: game.turn + 10,
        });
        let center = game.cities.get(capital).unwrap().districts[0];
        c::on_district_completed(&rules, &mut game, PlayerId(0), center);
        assert_eq!(game.board.get(PlotId(3)).unwrap().owner, Some(PlayerId(0)));
        assert_eq!(
            game.units.get(own).unwrap().movement,
            MovementPoints::from_whole(if stopped { 0 } else { 3 })
        );
        assert_eq!(
            game.units.get(own).unwrap().movement_start,
            Some(MovementPoints::from_whole(3))
        );
        game.cities
            .get_mut(capital)
            .unwrap()
            .owner_before_occupation = Some(PlayerId(2));
        game.systems.pending_captures.insert(
            capital,
            c6_sim::systems::PendingCapture {
                captor: PlayerId(0),
                previous_owner: PlayerId(2),
            },
        );
        game.active_player = PlayerId(0);
        visibility::refresh_visibility(&rules, &mut game);
        let mut sim = restore(&rules, game);
        sim.execute(
            PlayerId(0),
            Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
                city: capital,
                disposition: c6_sim::systems::CaptureDisposition::Raze,
            }),
        )
        .unwrap();
        assert_eq!(sim.game.board.get(PlotId(3)).unwrap().owner, None);
        assert_eq!(
            sim.game.units.get(own).unwrap().movement,
            MovementPoints::from_whole(if stopped { 0 } else { 2 })
        );
        assert_eq!(
            sim.game.units.get(own).unwrap().movement_start,
            Some(MovementPoints::from_whole(2))
        );
        let _ = restore(&rules, sim.game);
    }
}

#[test]
fn military_electorate_uses_current_contact_cities_teams_and_diplomacy() {
    let (rules, mut game) = fixture();
    let target = PlayerId(0);
    let sponsor = PlayerId(1);
    let newcomer = PlayerId(2);
    let ally = PlayerId(3);
    let emergency_city = city(&mut game, 1, 10);
    c6_sim::engine::transfer_city(&rules, &mut game, emergency_city, target).unwrap();
    game.cities
        .get_mut(emergency_city)
        .unwrap()
        .owner_before_occupation = Some(sponsor);
    city(&mut game, 1, 20);
    city(&mut game, 2, 30);
    city(&mut game, 3, 40);
    let continent = c6_sim::geography::ContinentId(0);
    game.systems.geography.continents.extend([
        (PlotId(10), continent),
        (PlotId(20), continent),
        (PlotId(30), continent),
        (PlotId(40), continent),
    ]);
    game.players.get_mut(target).unwrap().met.remove(&target);
    game.players.get_mut(newcomer).unwrap().met.remove(&target);
    c::city_captured(&rules, &mut game, emergency_city, sponsor, target);
    assert_eq!(
        game.systems.congress.opportunities[0].eligible_proposers,
        [sponsor, ally]
    );
    let request = c::Command::Emergency(E::Propose { opportunity: 0 });
    game.players.get_mut(newcomer).unwrap().met.insert(target);
    assert!(c::validate(&rules, &game, newcomer, &request).is_err());
    game.players.get_mut(sponsor).unwrap().met.remove(&target);
    assert!(c::validate(&rules, &game, sponsor, &request).is_err());
    game.players.get_mut(sponsor).unwrap().met.insert(target);
    game.diplomacy.relation_mut(sponsor, target).friendship = true;
    decision(&rules, &mut game, sponsor.0, E::Propose { opportunity: 0 });
    game.turn += 1;
    c::on_round(&rules, &mut game);
    let mut teammate = game.clone();
    teammate.players.get_mut(target).unwrap().team = Some(7);
    teammate.players.get_mut(ally).unwrap().team = Some(7);
    assert!(c::open_voting(&rules, &mut teammate, &mut Vec::new()));
    assert_eq!(
        teammate.systems.congress.competitions[0].invited,
        [newcomer]
    );

    game.diplomacy.relation_mut(ally, target).friendship = true;
    assert!(c::open_voting(&rules, &mut game, &mut Vec::new()));
    assert_eq!(game.active_player, target);
    assert_eq!(game.systems.congress.competitions[0].invited, [newcomer]);
    let approve = c::Command::Emergency(E::Respond {
        competition: 0,
        join: true,
    });
    assert!(c::validate(&rules, &game, target, &approve).is_err());
    assert!(c::validate(&rules, &game, sponsor, &approve).is_err());
    assert!(c::validate(&rules, &game, ally, &approve).is_err());
    vote_against(&rules, &mut game, 0);
    decision(
        &rules,
        &mut game,
        newcomer.0,
        E::Vote {
            competition: 0,
            approve: true,
            votes: 2,
        },
    );
    game.turn += 1;
    c::on_round(&rules, &mut game);
    let competition = &game.systems.congress.competitions[0];
    assert!(competition.started);
    assert_eq!(
        competition.responses.keys().copied().collect::<Vec<_>>(),
        [newcomer]
    );
    assert!(!competition.scores.contains_key(&target));
}

#[test]
fn elimination_removes_a_saved_sponsor_even_after_actual_liberation() {
    let (rules, mut game) = fixture();
    game.world.victory_conditions = VictoryConditions::from_enabled([VictoryKind::Diplomacy]);
    let [target, eliminated, victim, other] = [PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3)];
    city(&mut game, target.0, 100);
    let occupied = city(&mut game, victim.0, 10);
    city(&mut game, victim.0, 20);
    city(&mut game, other.0, 30);
    let last_city = city(&mut game, eliminated.0, 2);
    game.cities.get_mut(last_city).unwrap().hp = 1;
    let continent = c6_sim::geography::ContinentId(0);
    game.systems
        .geography
        .continent_names
        .insert(continent, "Pangaea".into());
    for plot in [2, 10, 20, 30] {
        game.systems
            .geography
            .continents
            .insert(PlotId(plot), continent);
    }
    c6_sim::engine::transfer_city(&rules, &mut game, occupied, target).unwrap();
    game.cities
        .get_mut(occupied)
        .unwrap()
        .owner_before_occupation = Some(victim);
    c::city_captured(&rules, &mut game, occupied, victim, target);
    assert_eq!(
        game.systems.congress.opportunities[0].eligible_proposers,
        [eliminated, victim, other]
    );

    let attacker = unit(&mut game, target.0, "tank", 1);
    game.diplomacy.relation_mut(target, eliminated).at_war = true;
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = restore(&rules, game);
    sim.execute(
        target,
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker,
            target: AttackTarget::City(last_city),
        },
    )
    .unwrap();
    assert!(!sim.game.players.get(eliminated).unwrap().alive);
    sim.execute(
        target,
        Command::System(SystemCommand::ResolveCapturedCity {
            city: last_city,
            disposition: c6_sim::systems::CaptureDisposition::Liberate,
        }),
    )
    .unwrap();
    assert!(sim.game.players.get(eliminated).unwrap().alive);
    assert_eq!(sim.game.systems.congress.opportunities.len(), 1);
    assert_eq!(
        sim.game.systems.congress.opportunities[0].eligible_proposers,
        [victim, other]
    );
    let proposal = c::Command::Emergency(E::Propose { opportunity: 0 });
    assert!(c::validate(&rules, &sim.game, eliminated, &proposal).is_err());
    assert!(c::validate(&rules, &sim.game, other, &proposal).is_ok());
}
