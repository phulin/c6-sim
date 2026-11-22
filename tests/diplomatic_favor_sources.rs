use crate::owner_activation::next_activation;
use c6_sim::{
    Command, MovementPoints, Simulator,
    civilization::CivilizationSelection,
    congress::{Enactment, Resolution, ScoredCompetition, ScoredKind, Side, Target},
    diplomacy::{self, CasusBelli, Command as DiplomaticCommand, DiplomaticMission},
    engine,
    ids::*,
    model::*,
    production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game_with_roster},
    systems,
    tactics::{self, PillageTarget, RepairTarget},
};
use std::sync::Arc;

const OWNER: PlayerId = PlayerId(0);
const PARTNER: PlayerId = PlayerId(1);
const RIVAL: PlayerId = PlayerId(2);
const THIRD: PlayerId = PlayerId(3);

fn fixture() -> (Simulator, CityId, PlotId) {
    let mut rules = Ruleset::stock();
    rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    let rome = CivilizationSelection {
        civilization: "rome".into(),
        leader: "trajan".into(),
    };
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 4,
            city_states: 2,
            city_state_pool: Some(vec!["geneva".into(), "zanzibar".into()]),
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &[rome.clone(), rome.clone(), rome.clone(), rome],
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let found = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|command| matches!(command, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(OWNER, found).unwrap();
    let city = sim.game.players.get(OWNER).unwrap().capital.unwrap();
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim.game.board.neighbors(center)[0];
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(plot);
    *sim.game.board.get_mut(plot).unwrap() = Plot {
        terrain: Terrain::Grassland,
        owner: Some(OWNER),
        river: true,
        ..Default::default()
    };
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    for (id, player) in sim.game.players.iter_mut() {
        player.gold = 1_000_000;
        player.diplomatic_favor = 100;
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
        player.met.extend(
            [OWNER, PARTNER, RIVAL, THIRD]
                .into_iter()
                .filter(|&i| i != id),
        );
    }
    (sim, city, plot)
}

fn prepare_completion(sim: &mut Simulator, city: CityId, production: Production) {
    let actor = sim.game.active_player;
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: production.clone(),
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: production::QueueEdit::Append {
                item: Production::Unit("scout".into()),
            },
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &production).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost - 1).unwrap();
}

fn favor(sim: &Simulator, actor: PlayerId) -> i32 {
    sim.game.players.get(actor).unwrap().diplomatic_favor
}

fn end_turn_favor(sim: &mut Simulator, actor: PlayerId) -> i32 {
    let before = favor(sim, actor);
    sim.execute(actor, Command::EndTurn).unwrap();
    favor(sim, actor) - before
}

fn upkeep_favor(sim: &mut Simulator, actor: PlayerId) -> i32 {
    let before = favor(sim, actor);
    systems::on_player_turn(&sim.rules, &mut sim.game, actor);
    favor(sim, actor) - before
}

fn diplomacy(sim: &mut Simulator, actor: PlayerId, command: DiplomaticCommand) {
    diplomacy::apply_checked(&sim.rules, &mut sim.game, actor, command).unwrap();
}

fn mission(sim: &mut Simulator, from: PlayerId, to: PlayerId, embassy: bool, accept: bool) -> u32 {
    let offer = sim.game.systems.diplomacy.offers.len() as u32;
    diplomacy(
        sim,
        from,
        DiplomaticCommand::SendMission {
            target: to,
            embassy,
        },
    );
    if accept {
        diplomacy(sim, to, DiplomaticCommand::Respond { offer, accept });
    }
    offer
}

fn pillage(sim: &mut Simulator, plot: PlotId, target: PillageTarget) {
    let unit = sim.game.units.insert(Unit {
        owner: RIVAL,
        kind: "warrior".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game.players.get_mut(RIVAL).unwrap().units.push(unit);
    sim.game.diplomacy.relation_mut(OWNER, RIVAL).at_war = true;
    let command = tactics::Command::Pillage { unit, target };
    tactics::validate(&sim.rules, &sim.game, RIVAL, &command).unwrap();
    tactics::apply(&sim.rules, &mut sim.game, RIVAL, command);
}

#[test]
fn foreign_ministry_completion_and_operation_feed_one_signed_payout() {
    let (mut sim, city, plot) = fixture();
    let plaza = sim.game.districts.insert(District {
        kind: "government_plaza".into(),
        city,
        plot,
        buildings: ["ancestral_hall".into()].into_iter().collect(),
        ..Default::default()
    });
    sim.game.cities.get_mut(city).unwrap().districts.push(plaza);
    sim.game.board.get_mut(plot).unwrap().district = Some(plaza);
    sim.game.players.get_mut(OWNER).unwrap().government = "monarchy".into();
    assert_eq!(upkeep_favor(&mut sim, OWNER), 2);

    sim.game.systems.congress.scored.push(ScoredCompetition {
        kind: ScoredKind::NobelPeace,
        opened: sim.game.turn,
        deadline: sim.game.turn + 10,
        members: vec![OWNER],
        scores: [(OWNER, 0)].into(),
        last_scored_turn: sim.game.turn,
        resolved: false,
    });
    sim.game.systems.environment.emissions.insert(OWNER, 12_000);
    prepare_completion(
        &mut sim,
        city,
        Production::Building("foreign_ministry".into()),
    );
    let before = favor(&sim, OWNER);
    next_activation(&mut sim, OWNER);
    assert_eq!(favor(&sim, OWNER) - before, -1);
    assert_eq!(sim.game.systems.congress.scored[0].scores[&OWNER], 0);
    assert_eq!(end_turn_favor(&mut sim, OWNER), 2);
    assert_eq!(sim.game.systems.congress.scored[0].scores[&OWNER], 2_000);
    sim.game.systems.environment.emissions.clear();

    pillage(
        &mut sim,
        plot,
        PillageTarget::Building("foreign_ministry".into()),
    );
    assert_eq!(upkeep_favor(&mut sim, OWNER), 2);
    let repair = RepairTarget::Building {
        district: plaza,
        building: "foreign_ministry".into(),
    };
    tactics::validate_repair(&sim.rules, &sim.game, city, &repair).unwrap();
    tactics::complete_repair(&mut sim.game, repair);
    assert_eq!(upkeep_favor(&mut sim, OWNER), 5);

    engine::transfer_city(&sim.rules, &mut sim.game, city, RIVAL).unwrap();
    assert!(!sim.game.districts.contains(plaza));
    assert_eq!(upkeep_favor(&mut sim, OWNER), 2);
    assert_eq!(upkeep_favor(&mut sim, RIVAL), -5);
}

#[test]
fn diplomatic_quarter_counts_live_incoming_partners_through_mission_and_city_changes() {
    let (mut sim, city, plot) = fixture();
    mission(&mut sim, PARTNER, OWNER, false, true);
    mission(&mut sim, OWNER, PARTNER, false, true);
    mission(&mut sim, OWNER, RIVAL, false, true);
    mission(&mut sim, THIRD, OWNER, false, true);
    let pending = mission(&mut sim, RIVAL, OWNER, false, false);
    sim.game.players.get_mut(THIRD).unwrap().alive = false;

    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert("mathematics".into());
    prepare_completion(
        &mut sim,
        city,
        Production::District {
            kind: "diplomatic_quarter".into(),
            plot,
            layout: Default::default(),
        },
    );
    assert_eq!(upkeep_favor(&mut sim, OWNER), 0);
    let before = favor(&sim, OWNER);
    next_activation(&mut sim, OWNER);
    assert_eq!(favor(&sim, OWNER), before);
    assert_eq!(end_turn_favor(&mut sim, OWNER), 1);
    let quarter = sim.game.board.get(plot).unwrap().district.unwrap();

    sim.game
        .players
        .get_mut(PARTNER)
        .unwrap()
        .civics
        .insert("diplomatic_service".into());
    mission(&mut sim, PARTNER, OWNER, true, true);
    assert_eq!(upkeep_favor(&mut sim, OWNER), 1);
    diplomacy(
        &mut sim,
        OWNER,
        DiplomaticCommand::Respond {
            offer: pending,
            accept: true,
        },
    );
    assert_eq!(upkeep_favor(&mut sim, OWNER), 2);

    let mut damaged = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    pillage(&mut damaged, plot, PillageTarget::District);
    assert_eq!(upkeep_favor(&mut damaged, OWNER), 0);
    let repair = RepairTarget::District(quarter);
    tactics::validate_repair(&damaged.rules, &damaged.game, city, &repair).unwrap();
    tactics::complete_repair(&mut damaged.game, repair);
    assert_eq!(upkeep_favor(&mut damaged, OWNER), 1);

    diplomacy(
        &mut sim,
        PARTNER,
        DiplomaticCommand::DeclareWar {
            target: OWNER,
            casus_belli: CasusBelli::Surprise,
        },
    );
    let key = diplomacy::directed_key(PARTNER, OWNER);
    assert!(!sim.game.systems.diplomacy.missions.contains_key(&key));
    sim.game.systems.diplomacy.missions.insert(
        key,
        DiplomaticMission {
            from: PARTNER,
            to: OWNER,
            embassy: true,
        },
    );
    assert_eq!(upkeep_favor(&mut sim, OWNER), 1);

    diplomacy(
        &mut sim,
        OWNER,
        DiplomaticCommand::Denounce { target: RIVAL },
    );
    let key = diplomacy::directed_key(RIVAL, OWNER);
    assert!(!sim.game.systems.diplomacy.missions.contains_key(&key));
    sim.game.systems.diplomacy.missions.insert(
        key,
        DiplomaticMission {
            from: RIVAL,
            to: OWNER,
            embassy: false,
        },
    );
    assert_eq!(upkeep_favor(&mut sim, OWNER), 0);

    mission(&mut sim, PARTNER, RIVAL, false, true);
    engine::transfer_city(&sim.rules, &mut sim.game, city, RIVAL).unwrap();
    assert_eq!(upkeep_favor(&mut sim, OWNER), 0);
    assert_eq!(upkeep_favor(&mut sim, RIVAL), -4);
}

#[test]
fn orszaghaz_scales_current_suzerainty_after_treaty_organization() {
    let (mut sim, city, plot) = fixture();
    let mut states = sim.game.systems.diplomacy.city_states.iter();
    let (&matched, state) = states.next().unwrap();
    let category = state.category;
    let (&other, _) = states.next().unwrap();
    sim.game.players.get_mut(OWNER).unwrap().envoys = [(matched, 3), (other, 3)].into();
    sim.game.systems.congress.active.push(Enactment {
        resolution: Resolution::TreatyOrganization,
        target: Target::CityState(category.into()),
        side: Side::A,
        expires: sim.game.turn + 10,
    });
    assert_eq!(upkeep_favor(&mut sim, OWNER), 3);

    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert("sanitation".into());
    prepare_completion(
        &mut sim,
        city,
        Production::Wonder {
            kind: "orszaghaz".into(),
            plot,
            layout: Default::default(),
        },
    );
    let before = favor(&sim, OWNER);
    next_activation(&mut sim, OWNER);
    assert_eq!(favor(&sim, OWNER) - before, 3);
    assert_eq!(end_turn_favor(&mut sim, OWNER), 6);
    sim.game.players.get_mut(OWNER).unwrap().government = "classical_republic".into();
    sim.game.systems.congress.active[0].side = Side::B;
    assert_eq!(upkeep_favor(&mut sim, OWNER), 3);
    sim.game.systems.congress.active[0].expires = sim.game.turn;
    assert_eq!(upkeep_favor(&mut sim, OWNER), 5);

    let rival_envoys = diplomacy::effective_envoys(&sim.game, OWNER, matched) + 1;
    sim.game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .envoys
        .insert(matched, rival_envoys);
    assert_eq!(diplomacy::suzerain(&sim.game, matched), Some(RIVAL));
    assert_eq!(upkeep_favor(&mut sim, OWNER), 3);
    engine::transfer_city(&sim.rules, &mut sim.game, city, RIVAL).unwrap();
    assert_eq!(upkeep_favor(&mut sim, OWNER), 2);
    assert_eq!(upkeep_favor(&mut sim, RIVAL), -3);
}
