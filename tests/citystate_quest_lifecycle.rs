//! Independent approximate public-rule profile; no original-engine parity claim.
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use super::city_state_opening::found_city_state_capital;
use crate::owner_activation::next_activation;
use c6_sim::{
    Command, Simulator,
    action_space::Availability,
    content::stock_ruleset,
    culture::{self, Class, Payment},
    diplomacy::{self as d, Quest},
    engine::{self, GameEvent},
    ids::{CityId, PlayerId, PlotId, ReligionId},
    model::{Era, PlayerKind, Production, Religion, Terrain, Unit},
    production, query, religion,
    research::{self, ResearchKind},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const CS: PlayerId = PlayerId(2);
fn fixture() -> Simulator {
    let rules = stock_ruleset();
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = Simulator {
        rules: rules.into(),
        game,
    };
    for a in [A, B, CS] {
        for b in [A, B, CS] {
            if a != b {
                s.game.players.get_mut(a).unwrap().met.insert(b);
            }
        }
    }
    for (_, p) in s.game.players.iter_mut() {
        p.envoys.clear();
    }
    found_city_state_capital(&mut s, CS);
    s.game.systems.environment.hazards.clear();
    s.game.active_player = A;
    configuration_fixture::repair(&mut s, A);
    s.game.active_player = B;
    configuration_fixture::repair(&mut s, B);
    s.game.active_player = CS;
    s
}
fn authored_fixture() -> Simulator {
    let mut sim = fixture();
    let profile = "authored-city-state-quests".to_owned();
    std::sync::Arc::make_mut(&mut sim.rules).id = profile.clone();
    sim.game.ruleset_id = profile;
    sim
}
fn issue(s: &mut Simulator, actor: PlayerId, quest: Quest) {
    s.game.active_player = CS;
    s.execute(
        CS,
        Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest {
            target: actor,
            quest,
        })),
    )
    .unwrap();
}
fn pending(s: &Simulator, actor: PlayerId) -> Option<&Quest> {
    s.game.systems.diplomacy.city_states[&CS].quests.get(&actor)
}
fn envoys(s: &Simulator, actor: PlayerId) -> u32 {
    s.game
        .players
        .get(actor)
        .unwrap()
        .envoys
        .get(&CS)
        .copied()
        .unwrap_or(0)
}
fn resolution(s: &Simulator, actor: PlayerId, success: bool) -> bool {
    let state = &s.game.systems.diplomacy;
    (if success {
        &state.quest_completed_era
    } else {
        &state.quest_failed_era
    })
    .contains(&(CS, actor, s.game.world.era))
}
fn event(s: &mut Simulator, event: GameEvent) {
    d::on_citystate_event(&s.rules, &mut s.game, &event);
}
fn war(s: &mut Simulator, actor: PlayerId, target: PlayerId) {
    s.game.active_player = actor;
    s.execute(
        actor,
        Command::System(SystemCommand::Diplomacy(d::Command::DeclareWar {
            target,
            casus_belli: d::CasusBelli::Surprise,
        })),
    )
    .unwrap();
}
fn simulator_for(s: &Simulator, actor: PlayerId) -> Simulator {
    let mut game = s.game.clone();
    game.active_player = actor;
    Simulator {
        rules: s.rules.clone(),
        game,
    }
}
fn offers(s: &Simulator, recipient: PlayerId) -> bool {
    let issuer = simulator_for(s, CS);
    !issuer
        .player_view()
        .unwrap()
        .diplomatic_quest_options(recipient)
        .is_empty()
}

fn offers_quest(s: &Simulator, recipient: PlayerId, quest: &Quest) -> bool {
    let issuer = simulator_for(s, CS);
    issuer
        .player_view()
        .unwrap()
        .diplomatic_availability(&d::Command::IssueQuest {
            target: recipient,
            quest: quest.clone(),
        })
        == Some(Availability::Known)
}

fn founded_religion(s: &mut Simulator, founder: PlayerId) -> ReligionId {
    let faith = s.game.world.religions.insert(Religion {
        founder,
        name: format!("Faith {}", founder.0),
        ..Default::default()
    });
    s.game.players.get_mut(founder).unwrap().religion = Some(faith);
    faith
}

#[test]
fn conversion_quests_require_a_live_majority_and_reward_the_religion_founder() {
    let mut s = fixture();
    let [faith, rival] = [A, B].map(|founder| founded_religion(&mut s, founder));
    for actor in [A, B] {
        found_capital(&mut s, actor);
    }
    let [first, second, third] = [CS, B, A].map(|id| s.game.players.get(id).unwrap().cities[0]);
    engine::transfer_city(&s.rules, &mut s.game, second, CS).unwrap();
    for actor in [A, B] {
        issue(&mut s, actor, Quest::ConvertReligion);
    }

    religion::force_majority_by(&mut s.game, B, first, faith);
    let first_conversion = s.game.flow.pending_events.pop_front().unwrap();
    event(&mut s, first_conversion);
    assert_eq!(religion::empire_majority(&s.game, CS), None);
    assert_eq!(pending(&s, A), Some(&Quest::ConvertReligion));
    assert_eq!(envoys(&s, A), 0);

    engine::transfer_city(&s.rules, &mut s.game, third, CS).unwrap();
    religion::force_majority(&mut s.game, second, faith);
    religion::force_majority(&mut s.game, second, rival);
    religion::force_majority(&mut s.game, third, faith);
    assert_eq!(religion::empire_majority(&s.game, CS), Some(faith));

    let stale_conversion = s.game.flow.pending_events.pop_front().unwrap();
    event(&mut s, stale_conversion);
    assert_eq!(pending(&s, A), Some(&Quest::ConvertReligion));
    assert_eq!(envoys(&s, A), 0);

    let rival_conversion = s.game.flow.pending_events.pop_front().unwrap();
    event(&mut s, rival_conversion);
    let decisive_conversion = s.game.flow.pending_events.pop_front().unwrap();
    event(&mut s, decisive_conversion.clone());
    event(&mut s, decisive_conversion);
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, true));
    assert_eq!(envoys(&s, A), 1);
    assert_eq!(pending(&s, B), Some(&Quest::ConvertReligion));
    assert_eq!(envoys(&s, B), 0);
}

#[test]
fn conversion_before_transfer_into_the_issuer_cannot_complete_the_quest() {
    let mut s = fixture();
    let faith = founded_religion(&mut s, A);
    for actor in [A, B] {
        found_capital(&mut s, actor);
    }
    let [first, second, incoming] = [CS, B, A].map(|id| s.game.players.get(id).unwrap().cities[0]);
    engine::transfer_city(&s.rules, &mut s.game, second, CS).unwrap();
    issue(&mut s, A, Quest::ConvertReligion);
    religion::force_majority(&mut s.game, first, faith);
    let local_conversion = s.game.flow.pending_events.pop_front().unwrap();
    event(&mut s, local_conversion);
    assert_eq!(pending(&s, A), Some(&Quest::ConvertReligion));

    religion::force_majority(&mut s.game, incoming, faith);
    engine::transfer_city(&s.rules, &mut s.game, incoming, CS).unwrap();
    assert_eq!(religion::empire_majority(&s.game, CS), Some(faith));
    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    for s in [&mut s, &mut restored] {
        let foreign_conversion = s.game.flow.pending_events.pop_front().unwrap();
        event(s, foreign_conversion);
        assert_eq!(pending(s, A), Some(&Quest::ConvertReligion));
        assert_eq!(envoys(s, A), 0);
        assert!(!resolution(s, A, true));
    }
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}

fn district_order(s: &mut Simulator, actor: PlayerId, kind: &str) -> (CityId, Production, PlotId) {
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("writing".into());
    let city = s.game.players.get(actor).unwrap().cities[0];
    let plot = s
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            c6_sim::query::can_place_district(&s.rules, &s.game, city, plot, kind).is_ok()
        })
        .unwrap();
    let order = Production::District {
        kind: kind.into(),
        plot,
        layout: Default::default(),
    };
    (city, order, plot)
}

#[test]
fn holy_site_offer_respects_mvembas_construction_ban() {
    let mut s = fixture();
    for (actor, leader) in [(A, "mvemba_a_nzinga"), (B, "nzinga_mbande")] {
        let player = s.game.players.get_mut(actor).unwrap();
        player.civilization = "kongo".into();
        player.leader = leader.into();
        assert!(!player.technologies.contains("astrology"));
    }
    let request = |target| {
        Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest {
            target,
            quest: Quest::ConstructDistrict("holy_site".into()),
        }))
    };
    let view = s.player_view().unwrap();
    assert!(!view.allows(&request(A)).unwrap());
    assert!(view.allows(&request(B)).unwrap());
    assert!(
        view.diplomatic_quest_options(B)
            .iter()
            .any(|family| family.choices.contains(&request(B)))
    );
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(CS, request(A)).is_err());
    assert_eq!(s.snapshot_json().unwrap(), before);
    s.execute(CS, request(B)).unwrap();
    assert_eq!(
        pending(&s, B),
        Some(&Quest::ConstructDistrict("holy_site".into()))
    );

    found_capital(&mut s, A);
    engine::grant_research(&s.rules, &mut s.game, A, "astrology", false).unwrap();
    let city = s.game.players.get(A).unwrap().cities[0];
    let capital = s.game.cities.get(city).unwrap();
    let plot = *capital
        .territory
        .iter()
        .find(|&&plot| plot != capital.plot)
        .unwrap();
    let order = Command::SetProduction {
        city,
        production: Production::District {
            kind: "holy_site".into(),
            plot,
            layout: Default::default(),
        },
    };
    let result = s.execute(A, order);
    assert!(
        matches!(result, Err(engine::Error::Invalid(ref reason)) if reason.contains("Mvemba cannot construct Holy Sites")),
        "{result:?}"
    );
}

#[test]
fn reserved_replacement_is_eligible_and_rewards_only_when_finished() {
    let mut s = authored_fixture();
    let player = s.game.players.get_mut(A).unwrap();
    player.civilization = "korea".into();
    player.leader = "seondeok".into();
    let seowon = Quest::ConstructDistrict("seowon".into());
    let campus = Quest::ConstructDistrict("campus".into());
    assert!(offers_quest(&s, A, &seowon));
    assert!(!offers_quest(&s, A, &campus));
    assert!(!offers_quest(&s, B, &seowon));
    assert!(!offers_quest(
        &s,
        A,
        &Quest::ConstructDistrict("city_center".into())
    ));
    let before = s.snapshot_json().unwrap();
    assert!(
        s.execute(
            CS,
            Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest {
                target: A,
                quest: campus,
            })),
        )
        .is_err()
    );
    assert_eq!(s.snapshot_json().unwrap(), before);

    found_capital(&mut s, A);
    let city = s
        .game
        .cities
        .get(s.game.players.get(A).unwrap().cities[0])
        .unwrap();
    let hill = city
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != city.plot && c6_sim::geography::natural_wonder_at(&s.game, plot).is_none()
        })
        .unwrap();
    let tile = s.game.board.get_mut(hill).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.hills = true;
    tile.feature = None;
    tile.resource = None;
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let (city, production, plot) = district_order(&mut s, A, "seowon");
    s.execute(
        A,
        Command::SetProduction {
            city,
            production: production.clone(),
        },
    )
    .unwrap();
    let district = s.game.board.get(plot).unwrap().district.unwrap();
    assert!(!c6_sim::production::district_completed(
        s.game.districts.get(district).unwrap()
    ));
    issue(&mut s, A, seowon.clone());

    finish_round(&mut s);
    assert_eq!(pending(&s, A), Some(&seowon));
    assert_eq!(envoys(&s, A), 0);
    assert!(!resolution(&s, A, true));

    s.execute(
        A,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    s.execute(
        A,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    let cost =
        c6_sim::query::production_cost_in_city(&s.rules, &s.game, city, &production).unwrap();
    c6_sim::production::add(&s.rules, &mut s.game, city, cost).unwrap();
    next_activation(&mut s, A);
    assert!(c6_sim::production::district_completed(
        s.game.districts.get(district).unwrap()
    ));
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, true));
    assert_eq!(envoys(&s, A), 1);

    s.game.districts.get_mut(district).unwrap().pillaged = true;
    next_world_era(&mut s);
    assert!(offers(&s, A));
    assert!(!offers_quest(&s, A, &seowon));
    assert_eq!(envoys(&s, A), 1);
}

#[test]
fn district_purchase_rewards_its_recipient_and_city_transfer_does_not() {
    let mut s = fixture();
    for actor in [A, B] {
        let player = s.game.players.get_mut(actor).unwrap();
        player.civilization = "america".into();
        player.leader = "teddy_roosevelt".into();
        found_capital(&mut s, actor);
        issue(&mut s, actor, Quest::ConstructDistrict("campus".into()));
    }
    let (city, item, plot) = district_order(&mut s, B, "campus");
    let player = s.game.players.get_mut(B).unwrap();
    player.governors.push(c6_sim::model::Governor {
        kind: "reyna".into(),
        city: Some(city),
        promotions: [
            "harbormaster".into(),
            "tax_collector".into(),
            "contractor".into(),
        ]
        .into(),
        established_turn: s.game.turn,
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().governor = Some("reyna".into());
    let cost = c6_sim::query::purchase_cost(&s.rules, &s.game, B, city, &item, false).unwrap();
    s.game.players.get_mut(B).unwrap().gold.set_cents(cost);
    s.game.active_player = B;
    s.execute(
        B,
        Command::Purchase {
            city,
            item,
            currency: engine::Currency::Gold,
        },
    )
    .unwrap();
    assert!(pending(&s, B).is_none());
    assert!(resolution(&s, B, true));
    assert_eq!(envoys(&s, B), 1);
    assert_eq!(
        pending(&s, A),
        Some(&Quest::ConstructDistrict("campus".into()))
    );
    assert_eq!(envoys(&s, A), 0);

    engine::transfer_city(&s.rules, &mut s.game, city, A).unwrap();
    assert!(s.game.board.get(plot).unwrap().district.is_some());
    s.game.active_player = CS;
    finish_round(&mut s);
    assert_eq!(
        pending(&s, A),
        Some(&Quest::ConstructDistrict("campus".into()))
    );
    assert_eq!(envoys(&s, A), 0);
    assert!(!resolution(&s, A, true));
    assert_eq!(envoys(&s, B), 1);
}

#[test]
fn trade_route_rewards_its_recipient_and_issuer_at_establishment() {
    let mut s = fixture();
    let destination = s.game.players.get(CS).unwrap().cities[0];
    let destination_plot = s.game.cities.get(destination).unwrap().plot;
    let plots: Vec<_> = s.game.board.ids().collect();
    for &plot in &plots {
        let tile = s.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
    }
    for actor in [A, B] {
        let plot = plots
            .iter()
            .copied()
            .find(|&plot| {
                s.game
                    .board
                    .distance(plot, destination_plot)
                    .is_some_and(|d| (4..=6).contains(&d))
                    && s.game.board.get(plot).unwrap().owner.is_none()
                    && s.game.cities.iter().all(|(_, city)| {
                        s.game
                            .board
                            .distance(plot, city.plot)
                            .is_some_and(|d| d >= 4)
                    })
            })
            .unwrap();
        let (settler, _) = s
            .game
            .units
            .iter()
            .find(|(_, u)| u.owner == actor && u.kind == "settler")
            .unwrap();
        s.game.units.get_mut(settler).unwrap().plot = plot;
        found_capital(&mut s, actor);
        issue(&mut s, actor, Quest::TradeRoute);
    }
    let origin = s.game.players.get(A).unwrap().cities[0];
    let other_destination = s.game.players.get(B).unwrap().cities[0];
    let origin_plot = s.game.cities.get(origin).unwrap().plot;
    s.game.active_player = A;
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .civics
        .insert("foreign_trade".into());
    configuration_fixture::repair(&mut s, A);
    let trader = s.game.units.insert(Unit {
        owner: A,
        kind: "trader".into(),
        plot: origin_plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    let player = s.game.players.get_mut(A).unwrap();
    player.units.push(trader);
    player.discovered.extend(plots);
    for city in [destination, other_destination] {
        let plot = s.game.cities.get(city).unwrap().plot;
        player
            .known_plots
            .insert(plot, s.game.board.get(plot).unwrap().clone());
    }
    let order = |destination| {
        Command::System(SystemCommand::Trade(c6_sim::trade::Command::Establish {
            trader,
            destination,
        }))
    };

    s.execute(A, order(other_destination)).unwrap();
    assert_eq!(pending(&s, A), Some(&Quest::TradeRoute));
    assert_eq!(envoys(&s, A), 0);
    let route = s.game.trade_routes.ids().next().unwrap();
    c6_sim::trade::cancel(&mut s.game, route);
    s.game.units.get_mut(trader).unwrap().movement = c6_sim::MovementPoints::from_whole(2);

    let round = s.game.turn;
    s.execute(A, order(destination)).unwrap();
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, true));
    assert_eq!(envoys(&s, A), 1);
    assert_eq!(pending(&s, B), Some(&Quest::TradeRoute));
    assert_eq!(envoys(&s, B), 0);
    let route = s.game.trade_routes.ids().next().unwrap();
    c6_sim::trade::cancel(&mut s.game, route);
    assert_eq!(s.game.turn, round);
    assert!(s.game.trade_routes.ids().next().is_none());
    s.game.active_player = CS;
    finish_round(&mut s);
    assert_eq!(envoys(&s, A), 1);
}

fn finish_round(s: &mut Simulator) {
    let report = s.execute(CS, Command::EndTurn).unwrap();
    if let Some(free_cities) = report
        .next_player
        .filter(|&id| s.game.players.get(id).unwrap().kind == PlayerKind::FreeCities)
    {
        s.execute(free_cities, Command::EndTurn).unwrap();
    }
}

fn next_world_era(s: &mut Simulator) {
    // Advance through the final NPC activation to the world-era boundary.
    s.game.active_player = CS;
    s.game.turn = s.game.systems.environment.world_era_started + 59;
    let era = s.game.world.era;
    finish_round(s);
    assert!(s.game.world.era > era);
}

fn great_person_offer(s: &Simulator, actor: PlayerId, class: Class) -> bool {
    offers_quest(s, actor, &Quest::RecruitGreatPerson(class))
}

fn keep_last_candidate(s: &mut Simulator, class: Class) -> String {
    let last = culture::candidate(&s.game, class).unwrap().id.clone();
    s.game.systems.culture.claimed.extend(
        culture::roster()
            .iter()
            .filter(|person| person.class == class && person.id != last)
            .map(|person| person.id.clone()),
    );
    last
}

fn fund_candidate(s: &mut Simulator, actor: PlayerId, class: Class) {
    let person = culture::candidate(&s.game, class).unwrap();
    let points = culture::recruitment_cost(&s.game, actor, person);
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert(class.key().into(), points);
}

fn reserve_candidate(s: &mut Simulator, actor: PlayerId, class: Class) {
    fund_candidate(s, actor, class);
    s.game
        .systems
        .culture
        .people_effects
        .races
        .get_mut(&class)
        .unwrap()
        .reservation = Some(actor);
}

fn found_capital(s: &mut Simulator, actor: PlayerId) {
    s.game.active_player = actor;
    let (settler, _) = s
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == actor && unit.kind == "settler")
        .unwrap();
    s.execute(
        actor,
        Command::FoundCity {
            settler,
            name: format!("Capital {}", actor.0),
        },
    )
    .unwrap();
}

fn recruit(s: &mut Simulator, actor: PlayerId, class: Class) {
    fund_candidate(s, actor, class);
    s.game.active_player = actor;
    s.execute(
        actor,
        Command::System(SystemCommand::Culture(culture::Command::Recruit {
            class,
            payment: Payment::Points,
        })),
    )
    .unwrap();
}

#[test]
fn last_great_scientist_rewards_the_recruiter_and_fails_rival_quests() {
    let mut s = authored_fixture();
    found_capital(&mut s, A);
    let class = Class::Scientist;
    keep_last_candidate(&mut s, class);
    issue(&mut s, A, Quest::RecruitGreatPerson(class));
    issue(&mut s, B, Quest::RecruitGreatPerson(class));

    recruit(&mut s, A, class);
    assert!(culture::candidate(&s.game, class).is_none());
    assert!(pending(&s, A).is_none());
    assert!(pending(&s, B).is_none());
    assert!(resolution(&s, A, true));
    assert!(!resolution(&s, A, false));
    assert!(resolution(&s, B, false));
    assert!(!resolution(&s, B, true));
    assert_eq!(envoys(&s, A), 1);
    assert_eq!(envoys(&s, B), 0);
    assert!(!offers(&s, B));

    next_world_era(&mut s);
    assert!(offers(&s, B));
    s.game.active_player = CS;
    let before = s.snapshot_json().unwrap();
    assert!(!great_person_offer(&s, B, class));
    assert!(
        s.execute(
            CS,
            Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest {
                target: B,
                quest: Quest::RecruitGreatPerson(class),
            })),
        )
        .is_err()
    );
    assert_eq!(s.snapshot_json().unwrap(), before);
    issue(&mut s, B, Quest::RecruitGreatPerson(Class::Merchant));
}

#[test]
fn stock_pass_leaves_the_quest_until_a_great_person_is_recruited() {
    let mut s = fixture();
    found_capital(&mut s, B);
    let class = Class::Scientist;
    let last = keep_last_candidate(&mut s, class);
    let quest = Quest::RecruitGreatPerson(class);
    reserve_candidate(&mut s, A, class);
    s.game.active_player = A;
    let pass = Command::System(SystemCommand::Culture(culture::Command::Pass { class }));
    s.execute(A, pass.clone()).unwrap();
    let player = s.game.players.get_mut(A).unwrap();
    assert!(player.cities.is_empty());
    player.great_people_points.clear();
    player.gold.set_cents(0);
    player.faith = 0.into();
    assert!(great_person_offer(&s, A, class));
    issue(&mut s, A, quest.clone());
    assert_eq!(pending(&s, A), Some(&quest));

    reserve_candidate(&mut s, B, class);
    s.game.active_player = B;
    s.execute(B, pass).unwrap();
    assert!(s.game.systems.culture.skipped.contains(&last));
    assert!(culture::candidate(&s.game, class).is_none());
    d::on_round(&s.rules, &mut s.game);
    assert_eq!(pending(&s, A), Some(&quest));

    recruit(&mut s, B, Class::Merchant);
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, false));
    assert_eq!(envoys(&s, A), 0);
}

#[test]
fn stock_final_recruitment_rewards_the_recruiter_then_fails_the_rival() {
    let mut s = fixture();
    found_capital(&mut s, A);
    let class = Class::Scientist;
    keep_last_candidate(&mut s, class);
    for actor in [A, B] {
        issue(&mut s, actor, Quest::RecruitGreatPerson(class));
    }

    recruit(&mut s, A, class);
    assert!(culture::candidate(&s.game, class).is_none());
    assert!(pending(&s, A).is_none());
    assert!(pending(&s, B).is_none());
    assert!(resolution(&s, A, true));
    assert!(!resolution(&s, A, false));
    assert!(!resolution(&s, B, true));
    assert!(resolution(&s, B, false));
    assert_eq!(envoys(&s, A), 1);
    assert_eq!(envoys(&s, B), 0);
}

#[test]
fn last_prophet_grant_rewards_both_queued_recruiters() {
    let mut s = fixture();
    for actor in [A, B] {
        found_capital(&mut s, actor);
    }
    s.game.players.get_mut(B).unwrap().civilization = "arabia".into();
    s.game.max_religions = Some(2);
    for actor in [A, B] {
        issue(&mut s, actor, Quest::RecruitGreatPerson(Class::Prophet));
    }

    recruit(&mut s, A, Class::Prophet);
    assert_eq!(culture::remaining_prophets(&s.game), 0);
    assert!(culture::candidate(&s.game, Class::Prophet).is_none());
    for actor in [A, B] {
        assert!(pending(&s, actor).is_none());
        assert!(resolution(&s, actor, true));
        assert!(!resolution(&s, actor, false));
        assert_eq!(envoys(&s, actor), 1);
    }
}

#[test]
fn permanent_personal_eligibility_filters_prophet_and_writer_requests() {
    let mut s = fixture();
    found_capital(&mut s, A);
    s.game.max_religions = Some(3);
    recruit(&mut s, A, Class::Prophet);
    assert!(culture::candidate(&s.game, Class::Prophet).is_some());
    assert!(!great_person_offer(&s, A, Class::Prophet));
    assert!(great_person_offer(&s, B, Class::Prophet));
    let player = s.game.players.get_mut(B).unwrap();
    player.civilization = "kongo".into();
    player.leader = "mvemba_a_nzinga".into();
    assert!(!great_person_offer(&s, B, Class::Prophet));
    let player = s.game.players.get_mut(B).unwrap();
    player.civilization = "maori".into();
    player.leader = "kupe".into();
    assert!(!great_person_offer(&s, B, Class::Writer));
    assert!(great_person_offer(&s, B, Class::Prophet));
}

#[test]
fn authored_round_reconciles_founded_religion_and_global_slot_exhaustion() {
    for limit in [1, 2] {
        let mut s = authored_fixture();
        s.game.max_religions = Some(limit);
        let quest = Quest::RecruitGreatPerson(Class::Prophet);
        issue(&mut s, A, quest.clone());
        issue(&mut s, B, quest.clone());
        let religion = s.game.world.religions.insert(Religion {
            founder: A,
            name: "Founded religion".into(),
            ..Religion::default()
        });
        s.game.players.get_mut(A).unwrap().religion = Some(religion);
        assert_eq!(culture::remaining_prophets(&s.game), limit as usize);

        d::on_round(&s.rules, &mut s.game);
        assert!(pending(&s, A).is_none());
        assert!(resolution(&s, A, false));
        assert_eq!(pending(&s, B), (limit == 2).then_some(&quest));
        assert_eq!(resolution(&s, B, false), limit == 1);
        assert_eq!(envoys(&s, A), 0);
        assert_eq!(envoys(&s, B), 0);
    }
}

#[test]
fn world_era_preserves_the_opening_prophet_and_its_successor() {
    for draw_successor in [false, true] {
        let mut s = fixture();
        s.game.world.era = Era::Renaissance;
        if draw_successor {
            let class = Class::Prophet;
            let opening = culture::candidate(&s.game, class).unwrap().id.clone();
            let pass = Command::System(SystemCommand::Culture(culture::Command::Pass { class }));
            for actor in [A, B] {
                s.game.active_player = actor;
                reserve_candidate(&mut s, actor, class);
                s.execute(actor, pass.clone()).unwrap();
            }
            let people = &s.game.systems.culture.people_effects;
            assert!(s.game.systems.culture.skipped.contains(&opening));
            assert!(people.races.contains_key(&class));
            assert!(people.race_rng.is_empty());
            assert_eq!(
                culture::candidate(&s.game, class).unwrap().era,
                Era::Renaissance
            );
        }
        let standing = culture::candidate(&s.game, Class::Prophet)
            .unwrap()
            .id
            .clone();
        let quest = Quest::RecruitGreatPerson(Class::Prophet);
        issue(&mut s, A, quest.clone());
        next_world_era(&mut s);
        assert_eq!(s.game.world.era, Era::Industrial);
        assert_eq!(
            culture::candidate(&s.game, Class::Prophet).unwrap().id,
            standing
        );
        assert_eq!(pending(&s, A), Some(&quest));
        assert!(!resolution(&s, A, false));
        assert_eq!(envoys(&s, A), 0);
    }
}

#[test]
fn boost_success_precedes_instant_research_and_duplicate_callbacks() {
    for (civic, key) in [(false, "pottery"), (true, "craftsmanship")] {
        let mut s = fixture();
        issue(
            &mut s,
            A,
            if civic {
                Quest::BoostCivic(key.into())
            } else {
                Quest::BoostTechnology(key.into())
            },
        );
        if !civic {
            // Babylon's declared boost behavior forces instant discovery.
            s.game.players.get_mut(A).unwrap().civilization = "babylon".into();
        } else {
            let price = research::full_cost(&s.rules, &s.game, ResearchKind::Civic, key).unwrap();
            s.game
                .players
                .get_mut(A)
                .unwrap()
                .civic_research
                .investments
                .insert(key.into(), price - 1);
            s.game
                .players
                .get_mut(A)
                .unwrap()
                .civics
                .insert("code_of_laws".into());
        }
        let rng = serde_json::to_string(&s.game.rng).unwrap();
        research::grant_boost(
            &s.rules,
            &mut s.game,
            A,
            key,
            ResearchKind::from_civic(civic),
        )
        .unwrap();
        assert!(pending(&s, A).is_none());
        assert_eq!(envoys(&s, A), 1);
        assert!(resolution(&s, A, true));
        assert!(!resolution(&s, A, false));
        assert!(!s.game.flow.pending_events.is_empty());
        event(
            &mut s,
            GameEvent::ResearchCompleted {
                actor: A,
                key: key.into(),
                civic,
            },
        );
        event(
            &mut s,
            GameEvent::ResearchCompleted {
                actor: A,
                key: key.into(),
                civic,
            },
        );
        d::on_round(&s.rules, &mut s.game);
        assert_eq!(envoys(&s, A), 1);
        assert_eq!(serde_json::to_string(&s.game.rng).unwrap(), rng);
    }
}
#[test]
fn unboosted_research_fails_tech_and_civic_and_direct_research_succeeds() {
    for (civic, key) in [(false, "pottery"), (true, "craftsmanship")] {
        let mut s = fixture();
        issue(
            &mut s,
            A,
            if civic {
                Quest::BoostCivic(key.into())
            } else {
                Quest::BoostTechnology(key.into())
            },
        );
        engine::grant_research(&s.rules, &mut s.game, A, key, civic).unwrap();
        event(
            &mut s,
            GameEvent::ResearchCompleted {
                actor: A,
                key: key.into(),
                civic,
            },
        );
        assert!(pending(&s, A).is_none());
        assert!(resolution(&s, A, false));
        assert!(!resolution(&s, A, true));
        assert_eq!(envoys(&s, A), 0);
        assert!(!offers(&s, A));
        event(
            &mut s,
            GameEvent::ResearchCompleted {
                actor: A,
                key: key.into(),
                civic,
            },
        );
        assert_eq!(envoys(&s, A), 0);
    }
    let mut s = fixture();
    issue(&mut s, A, Quest::Research("pottery".into()));
    engine::grant_research(&s.rules, &mut s.game, A, "pottery", false).unwrap();
    event(
        &mut s,
        GameEvent::ResearchCompleted {
            actor: A,
            key: "pottery".into(),
            civic: false,
        },
    );
    assert_eq!(envoys(&s, A), 1);
    assert!(resolution(&s, A, true));
}
#[test]
fn compatibility_poll_resolves_boost_success_before_impossibility() {
    for boosted in [false, true] {
        let mut s = authored_fixture();
        issue(&mut s, A, Quest::BoostTechnology("pottery".into()));
        let p = s.game.players.get_mut(A).unwrap();
        p.technologies.insert("pottery".into());
        if boosted {
            p.boosted_techs.insert("pottery".into());
        }
        d::on_round(&s.rules, &mut s.game);
        assert!(pending(&s, A).is_none());
        assert_eq!(envoys(&s, A), u32::from(boosted));
        assert!(resolution(&s, A, boosted));
        assert!(!resolution(&s, A, !boosted));
    }
}

fn american_capital(s: &mut Simulator, actor: PlayerId) -> CityId {
    let player = s.game.players.get_mut(actor).unwrap();
    player.civilization = "america".into();
    player.leader = "teddy_roosevelt".into();
    found_capital(s, actor);
    s.game.players.get(actor).unwrap().cities[0]
}

fn open_land_unit_deployment(s: &mut Simulator, city: CityId) {
    let city = s.game.cities.get(city).unwrap();
    let deployment = s
        .game
        .board
        .neighbors(city.plot)
        .into_iter()
        .find(|&plot| {
            let tile = s.game.board.get(plot).unwrap();
            tile.owner.is_none_or(|owner| owner == city.owner)
                && !s.game.units.iter().any(|(_, unit)| unit.plot == plot)
        })
        .unwrap();
    s.game.board.get_mut(deployment).unwrap().terrain = Terrain::Grassland;
}

#[test]
fn quest_offer_requires_a_prerequisite_era_but_an_existing_scout_quest_can_be_levied() {
    let mut s = fixture();
    let [city, city_b] = [A, B].map(|actor| american_capital(&mut s, actor));
    let scout_quest = Quest::TrainUnit("scout".into());
    let archer_quest = Quest::TrainUnit("archer".into());
    let archer = Production::Unit("archer".into());
    assert!(!offers_quest(&s, B, &scout_quest));
    engine::grant_research(&s.rules, &mut s.game, B, "machinery", false).unwrap();
    let fresh = s.execute(
        B,
        Command::SetProduction {
            city: city_b,
            production: Production::Unit("scout".into()),
        },
    );
    assert!(
        matches!(fresh, Err(engine::Error::Invalid(ref reason)) if reason.contains("superseded")),
        "{fresh:?}"
    );
    s.execute(
        B,
        Command::SetProduction {
            city: city_b,
            production: Production::Unit("skirmisher".into()),
        },
    )
    .unwrap();

    s.game.active_player = CS;
    let request = Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest {
        target: B,
        quest: scout_quest.clone(),
    }));
    assert!(!s.player_view().unwrap().allows(&request).unwrap());
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(CS, request).is_err());
    assert_eq!(s.snapshot_json().unwrap(), before);
    assert!(
        !s.game
            .players
            .get(A)
            .unwrap()
            .technologies
            .contains("archery")
    );
    assert!(offers_quest(&s, A, &archer_quest));
    issue(&mut s, A, archer_quest.clone());
    finish_round(&mut s);
    assert_eq!(pending(&s, A), Some(&archer_quest));

    engine::grant_research(&s.rules, &mut s.game, A, "archery", false).unwrap();
    s.execute(
        A,
        Command::SetProduction {
            city,
            production: archer.clone(),
        },
    )
    .unwrap();
    open_land_unit_deployment(&mut s, city);
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &archer).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    next_activation(&mut s, A);
    assert!(
        s.game
            .units
            .iter()
            .any(|(_, unit)| unit.owner == A && unit.kind == "archer")
    );
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, true));
    assert!(!resolution(&s, A, false));
    assert_eq!(envoys(&s, A), 1);

    let open_plot = s
        .game
        .board
        .ids()
        .find(|&plot| {
            let tile = s.game.board.get(plot).unwrap();
            tile.owner.is_none()
                && query::is_passable_land(tile)
                && s.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    let (levied_scout, city_state_unit) = s
        .game
        .units
        .iter_mut()
        .find(|(_, unit)| unit.owner == CS)
        .unwrap();
    city_state_unit.kind = "scout".into();
    city_state_unit.plot = open_plot;
    assert!(!offers_quest(&s, B, &scout_quest));
    // An imported Scout quest exercises the levy callback independently of issuance.
    s.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&CS)
        .unwrap()
        .quests
        .insert(B, scout_quest);
    d::grant_envoys(&s.rules, &mut s.game, B, CS, 3);
    let player = s.game.players.get_mut(B).unwrap();
    player.civilization = "hungary".into();
    player.leader = "matthias_corvinus".into();
    let levy_price = d::levy_price(&s.rules, &s.game, B, CS);
    s.game
        .players
        .get_mut(B)
        .unwrap()
        .gold
        .set_cents(levy_price + 1);
    s.game.active_player = B;
    s.execute(
        B,
        Command::System(SystemCommand::Diplomacy(d::Command::LevyArmy {
            city_state: CS,
        })),
    )
    .unwrap();
    assert_eq!(s.game.units.get(levied_scout).unwrap().owner, B);
    assert!(pending(&s, B).is_none());
    assert!(resolution(&s, B, true));
    assert_eq!(envoys(&s, B), 6);
}

#[test]
fn statue_of_zeus_archers_respect_earlier_research_cancellation() {
    for cancel in [false, true] {
        let mut s = fixture();
        let city = american_capital(&mut s, A);
        let quest = Quest::TrainUnit("archer".into());
        issue(&mut s, A, quest.clone());
        issue(&mut s, B, quest.clone());

        // The wonder is complete. Its semantic listener deploys the free Archers.
        let capital = s.game.cities.get(city).unwrap();
        let plot = capital.plot;
        for &tile in &capital.territory {
            s.game.board.get_mut(tile).unwrap().terrain = Terrain::Grassland;
        }
        s.game.world.wonders.insert("statue_of_zeus".into(), city);
        engine::emit_game_event(
            &mut s.game,
            GameEvent::ProductionCompleted {
                actor: A,
                city,
                item: Production::Wonder {
                    kind: "statue_of_zeus".into(),
                    plot,
                    layout: Default::default(),
                },
                source: engine::ProductionSource::Production,
                plaza_legacy_resolved: false,
            },
        );
        if cancel {
            // This event precedes any UnitCreated event appended by the wonder listener.
            engine::grant_research(&s.rules, &mut s.game, A, "machinery", false).unwrap();
        }
        assert_eq!(pending(&s, A), Some(&quest));
        finish_round(&mut s);
        assert_eq!(
            s.game
                .units
                .iter()
                .filter(|(_, unit)| unit.owner == A && unit.kind == "archer")
                .count(),
            3
        );
        assert!(pending(&s, A).is_none());
        assert_eq!(resolution(&s, A, true), !cancel);
        assert_eq!(resolution(&s, A, false), cancel);
        assert_eq!(envoys(&s, A), u32::from(!cancel));
        assert_eq!(pending(&s, B), Some(&quest));
        assert_eq!(envoys(&s, B), 0);
    }
}

#[test]
fn royal_navy_dockyard_free_galley_completes_victorias_quest() {
    let mut s = fixture();
    let player = s.game.players.get_mut(A).unwrap();
    player.civilization = "england".into();
    player.leader = "victoria".into();
    found_capital(&mut s, A);
    let city = s.game.players.get(A).unwrap().cities[0];
    let center = s.game.cities.get(city).unwrap().plot;
    let water = s.game.board.neighbors(center);
    for plot in water {
        let tile = s.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Coast;
        tile.feature = None;
    }
    let galley = Quest::TrainUnit("galley".into());
    issue(&mut s, A, galley);
    for key in ["sailing", "celestial_navigation"] {
        engine::grant_research(&s.rules, &mut s.game, A, key, false).unwrap();
    }
    let (_, dockyard, plot) = district_order(&mut s, A, "royal_navy_dockyard");
    s.game.active_player = A;
    s.execute(
        A,
        Command::SetProduction {
            city,
            production: dockyard.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &dockyard).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    next_activation(&mut s, A);

    assert!(
        s.game
            .units
            .iter()
            .any(|(_, unit)| { unit.owner == A && unit.kind == "galley" && unit.plot == plot })
    );
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, true));
    assert_eq!(envoys(&s, A), 1);
}

#[test]
fn purchased_archer_completes_the_exact_recipient_quest() {
    let mut s = fixture();
    let city = american_capital(&mut s, A);
    let quest = Quest::TrainUnit("archer".into());
    issue(&mut s, A, quest.clone());
    issue(&mut s, B, quest.clone());
    engine::grant_research(&s.rules, &mut s.game, A, "archery", false).unwrap();
    open_land_unit_deployment(&mut s, city);
    let center = s.game.cities.get(city).unwrap().plot;
    s.game.active_player = A;
    let (warrior, _) = s
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == A && unit.plot == center && unit.kind == "warrior")
        .unwrap();
    let move_out = s
        .game
        .board
        .neighbors(center)
        .into_iter()
        .map(|to| Command::MoveUnit { unit: warrior, to })
        .find(|command| s.validate(A, command).is_ok())
        .unwrap();
    s.execute(A, move_out).unwrap();
    let item = Production::Unit("archer".into());
    let cost = query::purchase_cost(&s.rules, &s.game, A, city, &item, false).unwrap();
    s.game.players.get_mut(A).unwrap().gold.set_cents(cost);
    s.execute(
        A,
        Command::Purchase {
            city,
            item,
            currency: engine::Currency::Gold,
        },
    )
    .unwrap();
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, true));
    assert_eq!(envoys(&s, A), 1);
    assert_eq!(pending(&s, B), Some(&quest));
}

#[test]
fn training_before_queued_successor_research_completes_the_quest() {
    let mut s = fixture();
    let city = american_capital(&mut s, A);
    let quest = Quest::TrainUnit("archer".into());
    engine::grant_research(&s.rules, &mut s.game, A, "archery", false).unwrap();
    issue(&mut s, A, quest.clone());
    open_land_unit_deployment(&mut s, city);
    let order = Production::Unit("archer".into());
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &order).unwrap();
    production::select(&s.rules, &mut s.game, city, order).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut Vec::new()
    ));
    engine::grant_research(&s.rules, &mut s.game, A, "machinery", false).unwrap();
    assert_eq!(pending(&s, A), Some(&quest));

    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(s.snapshot_json().unwrap(), snapshot);
    finish_round(&mut s);
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, true));
    assert!(!resolution(&s, A, false));
    assert_eq!(envoys(&s, A), 1);
}

#[test]
fn claimed_automaton_warfare_unit_completes_the_robot_quest() {
    use c6_sim::environment;

    let mut s = fixture();
    let city = american_capital(&mut s, A);
    s.game.players.get_mut(A).unwrap().era = Era::Information;
    let kind = "giant_death_robot";
    issue(&mut s, A, Quest::TrainUnit(kind.into()));
    open_land_unit_deployment(&mut s, city);
    s.game
        .systems
        .environment
        .pending_unit_rewards
        .insert(A, vec![kind.into()]);
    let plot = environment::unit_reward_plots(&s.rules, &s.game, A, kind)[0];
    s.game.active_player = A;
    s.execute(
        A,
        Command::System(SystemCommand::Environment(
            environment::Command::ClaimUnitReward {
                kind: kind.into(),
                plot,
            },
        )),
    )
    .unwrap();
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, true));
    assert_eq!(envoys(&s, A), 1);
}

#[test]
fn scout_quest_fails_before_retained_production_rolls_over_to_skirmisher() {
    let mut s = fixture();
    let city = american_capital(&mut s, A);
    let quest = Quest::TrainUnit("scout".into());
    let scout = Production::Unit("scout".into());
    let skirmisher = Production::Unit("skirmisher".into());
    let select = |production: &Production| Command::SetProduction {
        city,
        production: production.clone(),
    };

    s.execute(A, select(&scout)).unwrap();
    let scout_work = 500;
    production::add(&s.rules, &mut s.game, city, scout_work).unwrap();
    s.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&CS)
        .unwrap()
        .quests
        .insert(A, quest);
    engine::grant_research(&s.rules, &mut s.game, A, "machinery", false).unwrap();
    s.execute(A, select(&skirmisher)).unwrap();
    let skirmisher_cost =
        query::production_cost_in_city(&s.rules, &s.game, city, &skirmisher).unwrap();
    let banked_work = skirmisher_cost / 2;
    production::add(&s.rules, &mut s.game, city, banked_work).unwrap();
    s.execute(A, select(&scout)).unwrap();
    let c = s.game.cities.get(city).unwrap();
    assert_eq!(c.owner, A);
    assert_eq!(c.production.as_ref(), Some(&scout));
    assert_eq!(c.production_bank.invested(&scout), scout_work);
    assert_eq!(c.production_bank.invested(&skirmisher), banked_work);
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, false));
    open_land_unit_deployment(&mut s, city);

    next_activation(&mut s, A);
    let c = s.game.cities.get(city).unwrap();
    assert_eq!(c.production.as_ref(), Some(&skirmisher));
    let rolled_work = c.production_bank.invested(&skirmisher);
    assert!(rolled_work > scout_work && rolled_work < banked_work);
    let old = c.production_bank.investment(&scout).unwrap();
    assert_eq!(old.invested, scout_work - rolled_work);
    assert!(pending(&s, A).is_none());

    production::add(&s.rules, &mut s.game, city, skirmisher_cost - rolled_work).unwrap();
    next_activation(&mut s, A);
    let c = s.game.cities.get(city).unwrap();
    assert!(c.production.is_none());
    assert!(c.production_bank.investment(&skirmisher).is_none());
    assert!(
        s.game
            .units
            .iter()
            .any(|(_, unit)| unit.owner == A && unit.kind == "skirmisher")
    );
    assert!(
        !s.game
            .units
            .iter()
            .any(|(_, unit)| unit.owner == A && unit.kind == "scout")
    );
    assert!(pending(&s, A).is_none());
    assert!(!resolution(&s, A, true));
    assert!(resolution(&s, A, false));
    assert_eq!(envoys(&s, A), 0);
}

#[test]
fn researched_successor_blocks_and_cancels_quests_without_strategic_stock() {
    let mut s = fixture();
    for actor in [A, B] {
        let player = s.game.players.get_mut(actor).unwrap();
        player.civilization = "america".into();
        player.leader = "teddy_roosevelt".into();
        found_capital(&mut s, actor);
    }
    let swordsman = Quest::TrainUnit("swordsman".into());
    let man_at_arms = Quest::TrainUnit("man_at_arms".into());
    for actor in [A, B] {
        engine::grant_research(&s.rules, &mut s.game, actor, "iron_working", false).unwrap();
    }
    s.game.active_player = CS;
    next_activation(&mut s, CS);
    issue(&mut s, A, swordsman.clone());
    engine::grant_research(&s.rules, &mut s.game, A, "apprenticeship", false).unwrap();
    let b = s.game.players.get_mut(B).unwrap();
    b.technologies.insert("apprenticeship".into());
    b.resources.clear();
    s.game.players.get_mut(A).unwrap().resources.clear();
    // Keep B in the source era to check the successor gate independently.
    assert!(!offers_quest(&s, B, &swordsman));
    finish_round(&mut s);
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, false));
    assert!(!resolution(&s, A, true));
    assert_eq!(envoys(&s, A), 0);
    assert!(!offers_quest(&s, B, &swordsman));
    s.game.players.get_mut(B).unwrap().era = Era::Medieval;
    assert!(offers_quest(&s, B, &man_at_arms));
}

#[test]
fn civic_cancels_only_when_the_exact_direct_upgrade_is_available() {
    let mut s = fixture();
    american_capital(&mut s, A);
    let b = s.game.players.get_mut(B).unwrap();
    b.civilization = "china".into();
    b.leader = "qin_shi_huang".into();
    let rules = std::sync::Arc::make_mut(&mut s.rules);
    rules
        .unique_content
        .get_mut("crouching_tiger")
        .unwrap()
        .replaces = Some("crossbowman".into());
    let crossbowman = rules.units.get_mut("crossbowman").unwrap();
    crossbowman.requirements.technology = None;
    crossbowman.requirements.civic = Some("craftsmanship".into());
    let quest = Quest::TrainUnit("archer".into());
    for actor in [A, B] {
        issue(&mut s, actor, quest.clone());
    }

    engine::grant_research(&s.rules, &mut s.game, B, "machinery", false).unwrap();
    engine::grant_research(&s.rules, &mut s.game, A, "craftsmanship", true).unwrap();
    engine::grant_research(&s.rules, &mut s.game, B, "craftsmanship", true).unwrap();
    finish_round(&mut s);
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, false));
    assert_eq!(pending(&s, B), Some(&quest));
    assert!(!resolution(&s, B, false));
    assert_eq!(envoys(&s, A), 0);
    assert_eq!(envoys(&s, B), 0);
}

#[test]
fn war_cancels_in_both_directions_and_keeps_unrelated_requests() {
    for actor in [A, CS] {
        let mut s = fixture();
        issue(&mut s, A, Quest::TrainUnit("archer".into()));
        issue(&mut s, B, Quest::TrainUnit("archer".into()));
        let rng = serde_json::to_string(&s.game.rng).unwrap();
        if actor == CS {
            // City-states use explicit rules-mandated war obligations, not major commands.
            d::enact_war_obligation(&mut s.game, CS, A).unwrap();
        } else {
            war(&mut s, A, CS);
        }
        assert!(pending(&s, A).is_none());
        assert!(pending(&s, B).is_some());
        assert!(resolution(&s, A, false));
        assert!(
            s.game
                .systems
                .diplomacy
                .quest_war_suspended
                .contains(&(CS, A))
        );
        d::on_unit_acquired(&s.rules, &mut s.game, A, "archer");
        assert_eq!(envoys(&s, A), 0);
        assert_eq!(serde_json::to_string(&s.game.rng).unwrap(), rng);
    }
}
#[test]
fn peace_requires_next_peaceful_world_era_and_persists_in_snapshot() {
    let mut s = fixture();
    issue(&mut s, A, Quest::TrainUnit("archer".into()));
    war(&mut s, A, CS);
    next_world_era(&mut s);
    assert!(!offers(&s, A));
    d::peace_after_liberation(&mut s.game, A, CS);
    assert!(!offers(&s, A));
    let json = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), json);
    assert!(!offers(&restored, A));
    let rng = serde_json::to_string(&restored.game.rng).unwrap();
    let stale = Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest {
        target: A,
        quest: Quest::TrainUnit("archer".into()),
    }));
    restored.game.active_player = CS;
    let before = restored.snapshot_json().unwrap();
    assert!(restored.execute(CS, stale).is_err());
    assert_eq!(restored.snapshot_json().unwrap(), before);
    assert_eq!(serde_json::to_string(&restored.game.rng).unwrap(), rng);
    next_world_era(&mut restored);
    assert!(
        !restored
            .game
            .systems
            .diplomacy
            .quest_war_suspended
            .contains(&(CS, A))
    );
    assert!(!offers(&restored, A));
    assert!(pending(&restored, A).is_some());
}
#[test]
fn pending_requests_carry_over_world_eras_and_personal_eras_do_not_renew() {
    let mut s = fixture();
    let quest = Quest::TrainUnit("archer".into());
    issue(&mut s, A, quest.clone());
    issue(&mut s, B, quest.clone());
    d::on_unit_acquired(&s.rules, &mut s.game, B, "archer");
    s.game.players.get_mut(B).unwrap().era = Era::Future;
    event(
        &mut s,
        GameEvent::EraChanged {
            actor: B,
            era: Era::Future,
        },
    );
    assert!(!offers(&s, B));
    next_world_era(&mut s);
    assert_eq!(pending(&s, A), Some(&quest));
    assert!(!offers(&s, B));
    assert!(pending(&s, B).is_some());
    next_world_era(&mut s);
    assert_eq!(pending(&s, A), Some(&quest));
    assert_eq!(envoys(&s, A), 0);
}
#[test]
fn aligned_war_cancels_but_peaceful_suzerain_change_keeps_request() {
    let mut s = fixture();
    issue(&mut s, A, Quest::TrainUnit("archer".into()));
    d::grant_envoys(&s.rules, &mut s.game, B, CS, 3);
    assert_eq!(d::suzerain(&s.game, CS), Some(B));
    assert!(pending(&s, A).is_some());
    d::grant_envoys(&s.rules, &mut s.game, A, CS, 4);
    assert_eq!(d::suzerain(&s.game, CS), Some(A));
    assert!(pending(&s, A).is_some());
    d::grant_envoys(&s.rules, &mut s.game, B, CS, 2);
    war(&mut s, A, B);
    assert!(c6_sim::systems::is_at_war(&s.game, CS, A));
    assert!(pending(&s, A).is_none());
    assert!(
        s.game
            .systems
            .diplomacy
            .quest_war_suspended
            .contains(&(CS, A))
    );
}
#[test]
fn suspension_validates_references_and_retains_historical_dead_issuers() {
    let mut s = fixture();
    s.game.systems.diplomacy.quest_war_suspended.insert((A, B));
    assert!(d::validate_state(&s.rules, &s.game).is_err());
    s.game.systems.diplomacy.quest_war_suspended.clear();
    s.game.systems.diplomacy.quest_war_suspended.insert((CS, A));
    s.game.players.get_mut(CS).unwrap().alive = false;
    assert!(d::validate_state(&s.rules, &s.game).is_ok());
    s.game.players.get_mut(CS).unwrap().kind = PlayerKind::Major;
    assert!(d::validate_state(&s.rules, &s.game).is_err());
}
#[test]
fn late_outpost_event_cannot_reward_a_different_new_objective() {
    let mut s = fixture();
    issue(&mut s, A, Quest::TrainUnit("archer".into()));
    // A stale semantic event must match both recipient and pending objective.
    event(
        &mut s,
        GameEvent::OutpostCleared {
            actor: A,
            actor_era: None,
            archaeology_recorded: false,
            plot: PlotId(0),
            unit: c6_sim::ids::UnitId(0),
            unit_plot: None,
        },
    );
    assert_eq!(pending(&s, A), Some(&Quest::TrainUnit("archer".into())));
    assert_eq!(envoys(&s, A), 0);
}
#[test]
fn opening_yields_fail_unboosted_requests_before_next_decision() {
    for (civic, key) in [(false, "pottery"), (true, "craftsmanship")] {
        let mut s = fixture();
        s.game.active_player = A;
        let settler = s
            .game
            .units
            .iter()
            .find(|(_, u)| u.owner == A && u.kind == "settler")
            .unwrap()
            .0;
        s.execute(
            A,
            Command::FoundCity {
                settler,
                name: "Research".into(),
            },
        )
        .unwrap();
        if civic {
            engine::grant_research(&s.rules, &mut s.game, A, "code_of_laws", true).unwrap();
            configuration_fixture::repair(&mut s, A);
        }
        let kind = ResearchKind::from_civic(civic);
        let price = research::full_cost(&s.rules, &s.game, kind, key).unwrap();
        issue(
            &mut s,
            A,
            if civic {
                Quest::BoostCivic(key.into())
            } else {
                Quest::BoostTechnology(key.into())
            },
        );
        s.game.active_player = A;
        s.execute(
            A,
            if civic {
                Command::ChooseCivic { civic: key.into() }
            } else {
                Command::ChooseResearch {
                    technology: key.into(),
                }
            },
        )
        .unwrap();
        let p = s.game.players.get_mut(A).unwrap();
        if civic {
            p.civic_research.investments.insert(key.into(), price - 1);
        } else {
            p.research.investments.insert(key.into(), price - 1);
        }
        // Complete the other genuine research choice and the city's production choice.
        s.execute(
            A,
            if civic {
                Command::ChooseResearch {
                    technology: "pottery".into(),
                }
            } else {
                Command::ChooseCivic {
                    civic: "code_of_laws".into(),
                }
            },
        )
        .unwrap();
        let city = s.game.players.get(A).unwrap().cities[0];
        s.execute(
            A,
            Command::SetProduction {
                city,
                production: c6_sim::model::Production::Unit("scout".into()),
            },
        )
        .unwrap();
        configuration_fixture::repair(&mut s, A);
        next_activation(&mut s, A);
        assert!(kind.completed(s.game.players.get(A).unwrap(), key));
        assert!(pending(&s, A).is_none());
        assert!(resolution(&s, A, false));
        assert_eq!(envoys(&s, A), 0);
        assert!(s.game.flow.pending_events.is_empty());
    }
}
#[test]
fn queued_research_snapshot_settles_once_and_reads_do_not_consume_rng() {
    let mut s = fixture();
    let quest = Quest::BoostTechnology("pottery".into());
    issue(&mut s, A, quest.clone());
    engine::grant_research(&s.rules, &mut s.game, A, "pottery", false).unwrap();
    d::on_round(&s.rules, &mut s.game);
    assert_eq!(pending(&s, A), Some(&quest));
    let saved = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &saved).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), saved);
    let rng = serde_json::to_string(&restored.game.rng).unwrap();
    for actor in [A, B, CS] {
        restored.game.active_player = actor;
        let view = restored.player_view().unwrap();
        let choices = view.diplomatic_quest_options(B);
        if actor != CS {
            assert!(choices.is_empty());
        }
    }
    assert_eq!(serde_json::to_string(&restored.game.rng).unwrap(), rng);
    finish_round(&mut restored);
    assert!(pending(&restored, A).is_none());
    assert_eq!(envoys(&restored, A), 0);
    assert!(resolution(&restored, A, false));
    d::on_round(&restored.rules, &mut restored.game);
    assert_eq!(envoys(&restored, A), 0);
}
#[test]
fn war_before_queued_outpost_clear_cannot_reward_or_resurrect() {
    let mut s = fixture();
    // Exercise the queued completion boundary after central removal has kept its clearer.
    let quest = Quest::DestroyBarbarianOutpost(PlotId(0));
    s.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&CS)
        .unwrap()
        .quests
        .insert(A, quest);
    engine::emit_game_event(
        &mut s.game,
        GameEvent::OutpostCleared {
            actor: A,
            actor_era: None,
            archaeology_recorded: false,
            plot: PlotId(0),
            unit: c6_sim::ids::UnitId(0),
            unit_plot: None,
        },
    );
    d::enact_war_obligation(&mut s.game, CS, A).unwrap();
    assert!(pending(&s, A).is_none());
    assert!(resolution(&s, A, false));
    while let Some(e) = s.game.flow.pending_events.pop_front() {
        event(&mut s, e);
    }
    assert!(pending(&s, A).is_none());
    assert_eq!(envoys(&s, A), 0);
    assert!(!resolution(&s, A, true));
}
#[test]
fn elimination_discards_pending_without_reward_and_liberation_retains_barrier() {
    let mut s = fixture();
    issue(&mut s, A, Quest::TrainUnit("archer".into()));
    issue(&mut s, B, Quest::TrainUnit("archer".into()));
    let first = s.game.players.get(CS).unwrap().cities[0];
    let extra = s.game.cities.insert(c6_sim::model::City {
        owner: CS,
        founder: CS,
        plot: PlotId(0),
        population: 1,
        ..Default::default()
    });
    s.game.players.get_mut(CS).unwrap().cities.push(extra);
    engine::transfer_city(&s.rules, &mut s.game, extra, B).unwrap();
    event(
        &mut s,
        GameEvent::CityCaptured {
            actor: B,
            city: extra,
            previous_owner: CS,
        },
    );
    assert!(pending(&s, A).is_some());
    d::enact_war_obligation(&mut s.game, CS, A).unwrap();
    engine::transfer_city(&s.rules, &mut s.game, first, B).unwrap();
    // Final structural loss discards requests before any semantic capture callback.
    assert!(pending(&s, B).is_none());
    event(
        &mut s,
        GameEvent::CityCaptured {
            actor: B,
            city: first,
            previous_owner: CS,
        },
    );
    assert_eq!(envoys(&s, B), 0);
    assert!(!resolution(&s, B, true));
    assert!(!resolution(&s, B, false));
    assert!(resolution(&s, A, false));
    engine::transfer_city(&s.rules, &mut s.game, first, CS).unwrap();
    d::peace_after_liberation(&mut s.game, A, CS);
    event(
        &mut s,
        GameEvent::CityLiberated {
            actor: A,
            city: first,
        },
    );
    assert_eq!(envoys(&s, A), 3);
    assert!(pending(&s, A).is_none());
    assert!(pending(&s, B).is_none());
    assert!(
        s.game
            .systems
            .diplomacy
            .quest_war_suspended
            .contains(&(CS, A))
    );
    assert!(resolution(&s, A, false));
    assert!(!resolution(&s, A, true));
}

#[test]
fn defeating_a_major_discards_its_pending_quest() {
    let mut s = fixture();
    let quest = Quest::TrainUnit("archer".into());
    issue(&mut s, A, quest.clone());
    issue(&mut s, B, quest.clone());
    let (settler, _) = s
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == A && unit.kind == "settler")
        .unwrap();

    s.game.active_player = A;
    s.execute(A, Command::DisbandUnit { unit: settler })
        .unwrap();
    assert!(!s.game.players.get(A).unwrap().alive);
    assert!(pending(&s, A).is_none());
    assert_eq!(pending(&s, B), Some(&quest));
    assert!(!resolution(&s, A, true));
    assert!(!resolution(&s, A, false));
    assert_eq!(envoys(&s, A), 0);
}

#[test]
fn previous_snapshot_schema_cannot_guess_missing_war_history() {
    let s = fixture();
    let saved: serde_json::Value = serde_json::from_str(&s.snapshot_json().unwrap()).unwrap();
    let previous = engine::SNAPSHOT_VERSION - 1;
    for envelope in [false, true] {
        let mut old = saved.clone();
        if envelope {
            old["version"] = previous.into();
        } else {
            old["game"]["schema_version"] = previous.into();
        }
        old["game"]["systems"]["diplomacy"]
            .as_object_mut()
            .unwrap()
            .remove("quest_war_suspended");
        assert!(Simulator::from_snapshot_json(s.rules.clone(), &old.to_string()).is_err());
    }
}
#[test]
fn war_without_request_blocks_same_era_peace_without_inventing_failed_history() {
    let mut s = fixture();
    war(&mut s, A, CS);
    assert!(
        s.game
            .systems
            .diplomacy
            .quest_war_suspended
            .contains(&(CS, A))
    );
    assert!(!resolution(&s, A, false));
    d::peace_after_liberation(&mut s.game, A, CS);
    assert!(!offers(&s, A));
    assert!(!resolution(&s, A, false));
    next_world_era(&mut s);
    assert!(!offers(&s, A));
    assert!(pending(&s, A).is_some());
    assert!(s.game.systems.diplomacy.quest_failed_era.is_empty());
}
#[test]
fn completed_request_stays_successful_after_war_without_a_second_reward() {
    let mut s = fixture();
    issue(&mut s, A, Quest::TrainUnit("archer".into()));
    d::on_unit_acquired(&s.rules, &mut s.game, A, "archer");
    assert_eq!(envoys(&s, A), 1);
    war(&mut s, A, CS);
    d::on_unit_acquired(&s.rules, &mut s.game, A, "archer");
    assert_eq!(envoys(&s, A), 0);
    assert!(resolution(&s, A, true));
    assert!(!resolution(&s, A, false));
    assert!(
        s.game
            .systems
            .diplomacy
            .quest_war_suspended
            .contains(&(CS, A))
    );
}
#[test]
fn contact_exposes_only_issuer_owned_choices_without_selecting_a_request() {
    let mut s = authored_fixture();
    s.game.players.get_mut(A).unwrap().met.remove(&CS);
    s.game.players.get_mut(CS).unwrap().met.remove(&A);
    assert!(!offers(&s, A));
    s.game.players.get_mut(A).unwrap().met.insert(CS);
    s.game.players.get_mut(CS).unwrap().met.insert(A);
    let rng = serde_json::to_string(&s.game.rng).unwrap();
    d::on_players_met(&s.rules, &mut s.game, A, CS);
    assert!(offers(&s, A));
    assert!(pending(&s, A).is_none());
    for actor in [A, B] {
        let major = simulator_for(&s, actor);
        let view = major.player_view().unwrap();
        assert!(view.diplomatic_quest_options(A).is_empty());
        assert!(view.diplomatic_quest_options(B).is_empty());
    }
    assert_eq!(serde_json::to_string(&s.game.rng).unwrap(), rng);
}
#[test]
fn dead_or_wrong_kind_participants_cannot_resolve_authored_quests() {
    for (participant, dead) in [(CS, true), (CS, false), (A, true), (A, false)] {
        let mut s = authored_fixture();
        issue(&mut s, A, Quest::TrainUnit("archer".into()));
        let p = s.game.players.get_mut(participant).unwrap();
        if dead {
            p.alive = false;
        } else {
            p.kind = if participant == CS {
                PlayerKind::Major
            } else {
                PlayerKind::CityState
            };
        }
        let rng = serde_json::to_string(&s.game.rng).unwrap();
        d::on_unit_acquired(&s.rules, &mut s.game, A, "archer");
        assert_eq!(envoys(&s, A), 0);
        assert!(!resolution(&s, A, true));
        assert!(!resolution(&s, A, false));
        assert!(pending(&s, A).is_some());
        assert_eq!(serde_json::to_string(&s.game.rng).unwrap(), rng);
    }
}
#[test]
fn structural_final_city_loss_discards_before_earlier_queued_research_callbacks() {
    for boost_objective in [false, true] {
        for captured_event_queued in [false, true] {
            let mut s = fixture();
            issue(
                &mut s,
                A,
                if boost_objective {
                    Quest::BoostTechnology("pottery".into())
                } else {
                    Quest::Research("pottery".into())
                },
            );
            engine::grant_research(&s.rules, &mut s.game, A, "pottery", false).unwrap();
            let city = s.game.players.get(CS).unwrap().cities[0];
            engine::transfer_city(&s.rules, &mut s.game, city, B).unwrap();
            assert!(pending(&s, A).is_none());
            assert!(!offers(&s, A));
            let capture = GameEvent::CityCaptured {
                actor: B,
                city,
                previous_owner: CS,
            };
            if captured_event_queued {
                engine::emit_game_event(&mut s.game, capture.clone());
            }
            let rng = serde_json::to_string(&s.game.rng).unwrap();
            while let Some(e) = s.game.flow.pending_events.pop_front() {
                event(&mut s, e);
            }
            if !captured_event_queued {
                event(&mut s, capture);
            }
            assert!(pending(&s, A).is_none());
            assert_eq!(envoys(&s, A), 0);
            assert!(!resolution(&s, A, true));
            assert!(!resolution(&s, A, false));
            assert_eq!(serde_json::to_string(&s.game.rng).unwrap(), rng);
        }
    }
}
#[test]
fn cityless_authored_issuer_cannot_advertise_issue_or_resolve_pending_objectives() {
    let mut s = authored_fixture();
    issue(&mut s, A, Quest::TrainUnit("archer".into()));
    s.game.players.get_mut(CS).unwrap().cities.clear();
    assert!(!offers(&s, B));
    let stale = d::Command::IssueQuest {
        target: B,
        quest: Quest::TrainUnit("archer".into()),
    };
    assert!(d::validate(&s.rules, &s.game, CS, &stale).is_err());
    d::on_unit_acquired(&s.rules, &mut s.game, A, "archer");
    assert_eq!(pending(&s, A), Some(&Quest::TrainUnit("archer".into())));
    assert_eq!(envoys(&s, A), 0);
    assert!(!resolution(&s, A, true));
    assert!(!resolution(&s, A, false));
}
#[test]
fn authored_quest_failure_requires_a_living_major_recipient() {
    for dead in [false, true] {
        let mut s = authored_fixture();
        issue(&mut s, A, Quest::BoostTechnology("pottery".into()));
        engine::grant_research(&s.rules, &mut s.game, A, "pottery", false).unwrap();
        let p = s.game.players.get_mut(A).unwrap();
        if dead {
            p.alive = false;
        } else {
            p.kind = PlayerKind::CityState;
        }
        event(
            &mut s,
            GameEvent::ResearchCompleted {
                actor: A,
                key: "pottery".into(),
                civic: false,
            },
        );
        assert!(pending(&s, A).is_some());
        assert!(!resolution(&s, A, false));
        assert!(!resolution(&s, A, true));
        assert_eq!(envoys(&s, A), 0);
    }
}
#[test]
fn razing_final_nonoriginal_city_uses_same_immediate_discard_boundary() {
    let mut s = fixture();
    issue(&mut s, A, Quest::TrainUnit("archer".into()));
    let original = s.game.players.get(CS).unwrap().cities[0];
    let plot = s
        .game
        .board
        .ids()
        .find(|&plot| {
            let tile = s.game.board.get(plot).unwrap();
            tile.city.is_none() && tile.owner.is_none() && query::is_passable_land(tile)
        })
        .unwrap();
    let extra = s.game.cities.insert(c6_sim::model::City {
        owner: CS,
        founder: B,
        owner_before_occupation: Some(B),
        plot,
        territory: [plot].into(),
        population: 1,
        ..Default::default()
    });
    let tile = s.game.board.get_mut(plot).unwrap();
    tile.owner = Some(CS);
    tile.city = Some(extra);
    s.game.players.get_mut(CS).unwrap().cities.push(extra);
    engine::transfer_city(&s.rules, &mut s.game, original, B).unwrap();
    assert!(pending(&s, A).is_some());
    // The public domain boundary exercises NPC loss; the major dispatcher does
    // not expose a city-state capture-disposition policy choice.
    s.game.systems.pending_captures.insert(
        extra,
        c6_sim::systems::PendingCapture {
            captor: CS,
            previous_owner: B,
        },
    );
    let command = SystemCommand::ResolveCapturedCity {
        city: extra,
        disposition: c6_sim::systems::CaptureDisposition::Raze,
    };
    c6_sim::systems::validate(&s.rules, &s.game, CS, &command).unwrap();
    c6_sim::systems::apply(&s.rules, &mut s.game, CS, command);
    assert!(pending(&s, A).is_none());
    assert!(s.game.players.get(CS).unwrap().cities.is_empty());
    assert!(!offers(&s, A));
    assert!(!resolution(&s, A, true));
    assert!(!resolution(&s, A, false));
    assert_eq!(envoys(&s, A), 0);
}
