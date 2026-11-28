//! Shared public-rule conversion profile; no native parity claim.
use c6_sim::action_space::resolves;
use c6_sim::city_economy::FoodBank;
use c6_sim::model::DistrictKind;
use c6_sim::{
    MovementPoints,
    diplomacy::{self, CityState, CityStateCategory, CityStateIdentity, Quest},
    engine::{Command, Simulator},
    environment::{Age, Dedication, HistoricMoment, historic_moment},
    geography::ContinentId,
    hex::Board,
    ids::*,
    model::*,
    religion::{self, Command as ReligionCommand},
    rules::Ruleset,
    setup::{self, GameConfig, GameSpeed},
    systems::SystemCommand,
};
use std::sync::Arc;
const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const C: PlayerId = PlayerId(2);
const DEFAULT_CITY_PLOTS: [PlotId; 3] = [PlotId(13), PlotId(57), PlotId(61)];

fn scenario() -> (Ruleset, Game, [CityId; 3]) {
    scenario_with_plots(DEFAULT_CITY_PLOTS)
}

fn authored_scenario(id: &str) -> (Ruleset, Game, [CityId; 3]) {
    let rules = Ruleset {
        id: id.into(),
        ..Ruleset::stock()
    };
    scenario_with_rules(rules, DEFAULT_CITY_PLOTS)
}

fn scenario_with_plots(plots: [PlotId; 3]) -> (Ruleset, Game, [CityId; 3]) {
    scenario_with_rules(Ruleset::stock(), plots)
}

fn scenario_with_rules(r: Ruleset, plots: [PlotId; 3]) -> (Ruleset, Game, [CityId; 3]) {
    let mut g = setup::new_game(
        &r,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.board = Board::new(12, 8, false, Plot::default());
    g.units = Default::default();
    g.systems.environment.hazards.clear();
    g.systems.environment.volcano_sites = Some(Vec::new());
    g.systems.environment.volcano_active_until.clear();
    g.systems.environment.volcano_erupting_through.clear();
    g.systems.geography = Default::default();
    g.systems.geography.continents = g.board.ids().map(|id| (id, ContinentId(0))).collect();
    g.systems
        .geography
        .continent_names
        .insert(ContinentId(0), "Synthetic continent".into());
    g.systems.geography.knowledge.clear();
    for (id, p) in g.players.iter_mut() {
        // Preexisting contacts isolate the conversion-related Era Score.
        p.met
            .extend([A, B, C].into_iter().filter(|&other| other != id));
        p.units.clear();
        p.cities.clear();
        p.civilization = "rome".into();
        p.leader = "trajan".into();
        p.known_cliff_edges.clear();
        p.capital = None;
        p.capital_identity = None;
        p.visible = g.board.ids().collect();
        p.discovered = g.board.ids().collect();
        p.known_plots = g
            .board
            .ids()
            .map(|id| (id, g.board.get(id).unwrap().clone()))
            .collect();
        p.gold.set_cents(1_000_000);
    }
    let cities = [(A, plots[0]), (B, plots[1]), (C, plots[2])].map(|(owner, plot)| {
        let city = g.cities.insert(City {
            owner,
            founder: owner,
            plot,
            hp: 200,
            population: 6,
            food: FoodBank::from_hundredths(50),
            loyalty: 100,
            territory: [plot].into(),
            ..Default::default()
        });
        let district = g.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..Default::default()
        });
        g.cities.get_mut(city).unwrap().districts.push(district);
        let t = g.board.get_mut(plot).unwrap();
        t.city = Some(city);
        t.district = Some(district);
        t.owner = Some(owner);
        let p = g.players.get_mut(owner).unwrap();
        p.cities.push(city);
        if p.capital.is_none() {
            p.capital = Some(city);
            p.capital_identity = Some(c6_sim::capital::CapitalIdentity {
                first_founded_plot: plot,
                domination_city: city,
            });
        }
        city
    });
    (r, g, cities)
}
fn unit(g: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = g.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(4),
        attacks_remaining: 1,
        charges: 3,
        ..Default::default()
    });
    g.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn faith(g: &mut Game, city: CityId, faith: ReligionId, amount: i32) {
    let c = g.cities.get_mut(city).unwrap();
    c.religious_pressure = [(faith, amount)].into();
    c.religious_pressure_subunits.clear();
    religion::recompute_followers(c);
}
fn raw_pressure(game: &Game, city: CityId, religion: ReligionId) -> i64 {
    let city = game.cities.get(city).unwrap();
    let whole = city.religious_pressure.get(&religion).copied().unwrap_or(0);
    let subunits = city
        .religious_pressure_subunits
        .get(&religion)
        .copied()
        .unwrap_or(0);
    i64::from(whole) * 256 + i64::from(subunits)
}
fn religions(g: &mut Game) -> [ReligionId; 3] {
    [A, B, C].map(|actor| {
        let id = g.world.religions.insert(Religion {
            founder: actor,
            name: format!("Faith {}", actor.0),
            ..Default::default()
        });
        g.players.get_mut(actor).unwrap().religion = Some(id);
        let e = g.systems.environment.eras.entry(actor).or_default();
        e.age = Age::Normal;
        e.dedications = [Dedication::Exodus].into();
        id
    })
}
fn fez(rules: &Ruleset, g: &mut Game, owner: PlayerId) -> PlayerId {
    let cs = g.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        civilization: "city_state".into(),
        government: "chiefdom".into(),
        government_history: c6_sim::government::initial_history("chiefdom"),
        last_adopted_government_by_tier: Default::default(),
        ..Default::default()
    });
    g.systems.diplomacy.city_states.insert(
        cs,
        CityState {
            identity: CityStateIdentity::Other("fez".into()),
            category: CityStateCategory::Scientific,
            quests: Default::default(),
        },
    );
    g.players.get_mut(owner).unwrap().envoys.insert(cs, 3);
    c6_sim::district_pricing::refresh(rules, g, cs);
    cs
}
fn missionary(g: &mut Game, owner: PlayerId, city: CityId, religion: ReligionId) -> UnitId {
    let plot = g.board.neighbors(g.cities.get(city).unwrap().plot)[0];
    g.players
        .get_mut(owner)
        .unwrap()
        .visible
        .insert(g.cities.get(city).unwrap().plot);
    let id = unit(g, owner, "missionary", plot);
    let u = g.units.get_mut(id).unwrap();
    u.religion = Some(religion);
    // A strong synthetic unit isolates the consequence boundary from pressure tuning.
    u.religious_strength = 1000;
    id
}
fn execute(s: &mut Simulator, actor: PlayerId, command: ReligionCommand) {
    s.execute(actor, Command::System(SystemCommand::Religion(command)))
        .unwrap();
}
fn replay(s: &Simulator) -> Simulator {
    Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap()
}
fn assert_same(a: &Simulator, b: &Simulator) {
    assert_eq!(
        serde_json::to_value(&a.game).unwrap(),
        serde_json::to_value(&b.game).unwrap()
    );
    assert_eq!(a.game.rng, b.game.rng);
}
fn end(s: &mut Simulator) {
    let actor = s.game.active_player;
    for _ in 0..40 {
        let view = s.player_view().unwrap();
        if view.obligations().is_empty() {
            break;
        }
        let command = view
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|c| view.obligations().iter().any(|need| resolves(need, c)))
            .unwrap();
        s.execute(actor, command).unwrap();
    }
    s.execute(actor, Command::EndTurn).unwrap();
}
#[test]
fn foreign_faith_spread_separates_converter_beliefs_quest_and_dedication() {
    let (r, mut g, c) = scenario();
    g.systems.environment.speed_percent = GameSpeed::Quick.percent();
    let f = religions(&mut g);
    let cs = fez(&r, &mut g, A);
    // The fixture establishes Fez's suzerain by seeding envoys.
    let suzerain = diplomacy::suzerain(&g, cs).unwrap();
    historic_moment(
        &mut g,
        suzerain,
        HistoricMoment::CityStateFirstSuzerain { city_state: cs },
    );
    for major in [A, B] {
        g.players.get_mut(major).unwrap().met.insert(cs);
        g.players.get_mut(cs).unwrap().met.insert(major);
    }
    // This city-state has a quest for B's founded faith and a decoy A quest.
    c6_sim::engine::transfer_city(&r, &mut g, c[2], cs).unwrap();
    g.systems.diplomacy.city_states.get_mut(&cs).unwrap().quests =
        [(A, Quest::ConvertReligion), (B, Quest::ConvertReligion)].into();
    g.world
        .religions
        .get_mut(f[1])
        .unwrap()
        .beliefs
        .insert("religious_unity".into());
    faith(&mut g, c[2], f[2], 100);
    let u = missionary(&mut g, A, c[2], f[1]);
    let rng = g.rng.clone();
    let [actor_score, founder_score] = [A, B].map(|id| g.players.get(id).unwrap().era_score);
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let mut restored = replay(&s);
    for state in [&mut s, &mut restored] {
        execute(
            state,
            A,
            ReligionCommand::Spread {
                unit: u,
                city: c[2],
            },
        );
    }
    assert_same(&s, &restored);
    assert_eq!(
        religion::majority(s.game.cities.get(c[2]).unwrap()),
        Some(f[1])
    );
    assert_eq!(s.game.players.get(A).unwrap().research.overflow, 8000);
    assert_eq!(s.game.players.get(B).unwrap().research.overflow, 0);
    assert_eq!(s.game.players.get(B).unwrap().envoys[&cs], 2); // Unity plus quest
    assert!(
        s.game.systems.diplomacy.city_states[&cs]
            .quests
            .contains_key(&A)
    );
    assert!(
        !s.game.systems.diplomacy.city_states[&cs]
            .quests
            .contains_key(&B)
    );
    assert_eq!(s.game.players.get(A).unwrap().era_score, actor_score);
    assert_eq!(s.game.players.get(B).unwrap().era_score, founder_score + 2);
    assert_eq!(s.game.systems.diplomacy.conversions.last().unwrap().by, A);
    assert!(
        s.game
            .cities
            .get(c[2])
            .unwrap()
            .religion_status
            .as_ref()
            .unwrap()
            .initiated
            .contains(&f[1])
    );
    assert_eq!(s.game.rng, rng);
    assert_same(&s, &replay(&s));
}
#[test]
fn authored_first_actor_history_survives_no_suzerainty_anarchy_and_multiple_actors() {
    for (anarchy, speed_percent, science_reward) in
        [(false, GameSpeed::Epic.percent(), 18000), (true, 0, 12000)]
    {
        let (r, mut g, c) = authored_scenario("authored-conversion");
        g.systems.environment.speed_percent = speed_percent;
        let f = religions(&mut g);
        let cs = fez(&r, &mut g, A);
        if anarchy {
            let p = g.players.get_mut(A).unwrap();
            p.government_history.insert(p.government.to_string(), 2);
            p.government_phase = c6_sim::government::GovernmentPhase::Anarchy {
                remaining_owner_settlements: 0,
            };
            p.policies.clear();
        } else {
            g.players.get_mut(A).unwrap().envoys.remove(&cs);
        }
        let u = missionary(&mut g, A, c[2], f[1]);
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        execute(
            &mut s,
            A,
            ReligionCommand::Spread {
                unit: u,
                city: c[2],
            },
        );
        assert!(s.game.systems.diplomacy.fez_converted.contains(&(A, c[2])));
        assert_eq!(s.game.players.get(A).unwrap().research.overflow, 0);
        s.game.players.get_mut(A).unwrap().government_phase =
            c6_sim::government::GovernmentPhase::Stable;
        s.game.players.get_mut(A).unwrap().envoys.insert(cs, 3);
        faith(&mut s.game, c[2], f[2], 100);
        let u = missionary(&mut s.game, A, c[2], f[1]);
        let mut restored = replay(&s);
        execute(
            &mut s,
            A,
            ReligionCommand::Spread {
                unit: u,
                city: c[2],
            },
        );
        execute(
            &mut restored,
            A,
            ReligionCommand::Spread {
                unit: u,
                city: c[2],
            },
        );
        assert_same(&s, &restored);
        assert_eq!(s.game.players.get(A).unwrap().research.overflow, 0);
        // Another actual converter has independent first history, even of the same faith.
        s.game.players.get_mut(A).unwrap().envoys.remove(&cs);
        s.game.players.get_mut(B).unwrap().envoys.insert(cs, 3);
        s.game.active_player = B;
        faith(&mut s.game, c[2], f[2], 100);
        let u = missionary(&mut s.game, B, c[2], f[1]);
        execute(
            &mut s,
            B,
            ReligionCommand::Spread {
                unit: u,
                city: c[2],
            },
        );
        assert_eq!(
            s.game.players.get(B).unwrap().research.overflow,
            science_reward
        );
        assert_eq!(s.game.players.get(B).unwrap().era_score, 2); // no repeated first-faith Exodus
    }
}
#[test]
fn war_and_holy_moments_stack_recur_and_preserve_component_taj_profile() {
    for taj in [false, true] {
        let (r, mut g, c) = scenario();
        let f = religions(&mut g);
        fez(&r, &mut g, A);
        g.world.religions.get_mut(f[2]).unwrap().holy_city = Some(c[2]);
        g.diplomacy.relation_mut(A, C).at_war = true;
        if taj {
            g.world.wonders.insert("taj_mahal".into(), c[0]);
            g.cities.get_mut(c[0]).unwrap().territory.insert(PlotId(14));
            let plot = g.board.get_mut(PlotId(14)).unwrap();
            plot.owner = Some(A);
            plot.wonder = Some("taj_mahal".into());
        }
        let u = missionary(&mut g, A, c[2], f[0]);
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        execute(
            &mut s,
            A,
            ReligionCommand::Spread {
                unit: u,
                city: c[2],
            },
        );
        assert_eq!(
            s.game.players.get(A).unwrap().era_score,
            if taj { 12 } else { 9 }
        );
        // An unchanged-majority spread is not another moment.
        let u = missionary(&mut s.game, A, c[2], f[0]);
        let before = s.game.players.get(A).unwrap().era_score;
        execute(
            &mut s,
            A,
            ReligionCommand::Spread {
                unit: u,
                city: c[2],
            },
        );
        assert_eq!(s.game.players.get(A).unwrap().era_score, before);
        faith(&mut s.game, c[2], f[2], 100);
        let u = missionary(&mut s.game, A, c[2], f[0]);
        let mut restored = replay(&s);
        execute(
            &mut s,
            A,
            ReligionCommand::Spread {
                unit: u,
                city: c[2],
            },
        );
        execute(
            &mut restored,
            A,
            ReligionCommand::Spread {
                unit: u,
                city: c[2],
            },
        );
        assert_same(&s, &restored);
        assert_eq!(
            s.game.players.get(A).unwrap().era_score - before,
            if taj { 4 } else { 3 }
        );
        assert!(
            s.game.systems.environment.historic_moments[&A]
                .contains(&format!("religion-conversion-holy:{}", c[2].0))
        );
        assert!(
            s.game.systems.environment.historic_moments[&A]
                .contains(&format!("religion-conversion-war:{}", c[2].0))
        );
    }
}
#[test]
fn passive_founder_activation_credits_founder_without_actor_or_emergency() {
    let (r, mut g, c) = scenario();
    let f = religions(&mut g);
    fez(&r, &mut g, B);
    faith(&mut g, c[0], f[1], 10000);
    g.world.religions.get_mut(f[2]).unwrap().holy_city = Some(c[2]);
    // The organized faith wins the remainder tie at 420 pressure.
    faith(&mut g, c[2], f[1], 419);
    assert_eq!(religion::majority(g.cities.get(c[2]).unwrap()), None);
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let mut restored = replay(&s);
    end(&mut s);
    end(&mut restored);
    assert_eq!(s.game.active_player, B);
    assert_same(&s, &restored);
    assert_eq!(
        religion::majority(s.game.cities.get(c[2]).unwrap()),
        Some(f[1])
    );
    assert!(!s.game.systems.diplomacy.fez_converted.contains(&(B, c[2])));
    assert!(s.game.systems.diplomacy.conversions.is_empty());
    assert!(
        s.game
            .systems
            .congress
            .opportunities
            .iter()
            .all(|o| !matches!(o.kind, c6_sim::congress::EmergencyKind::Religious { .. }))
    );
    assert!(s.game.systems.religion.converted.contains(&(f[1], c[2])));
    assert!(
        s.game.systems.environment.eras[&B]
            .milestones
            .contains(&format!("converted:{}", c[2].0))
    );
}
#[test]
fn removal_foreign_faith_and_forced_conversion_do_not_invent_spread_offenses() {
    let (r, mut g, c) = scenario();
    let f = religions(&mut g);
    fez(&r, &mut g, A);
    g.world.religions.get_mut(f[2]).unwrap().holy_city = Some(c[0]);
    {
        let city = g.cities.get_mut(c[0]).unwrap();
        city.religious_pressure = [(f[1], 900), (f[2], 1000)].into();
        religion::recompute_followers(city);
    }
    let u = unit(&mut g, A, "inquisitor", PlotId(13));
    g.units.get_mut(u).unwrap().religion = Some(f[1]);
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let mut restored = replay(&s);
    execute(
        &mut s,
        A,
        ReligionCommand::RemoveHeresy {
            unit: u,
            city: c[0],
        },
    );
    execute(
        &mut restored,
        A,
        ReligionCommand::RemoveHeresy {
            unit: u,
            city: c[0],
        },
    );
    assert_same(&s, &restored);
    assert_eq!(
        religion::majority(s.game.cities.get(c[0]).unwrap()),
        Some(f[1])
    );
    assert_eq!(s.game.players.get(A).unwrap().research.overflow, 0);
    assert_eq!(s.game.players.get(B).unwrap().era_score, 2);
    assert!(s.game.systems.diplomacy.conversions.is_empty());
    assert!(s.game.systems.congress.opportunities.is_empty());
    religion::force_majority_by(&mut s.game, A, c[2], f[0]);
    // Settle the existing semantic queue through a real policy command.
    let u = missionary(&mut s.game, A, c[2], f[0]);
    execute(
        &mut s,
        A,
        ReligionCommand::Spread {
            unit: u,
            city: c[2],
        },
    );
    assert!(s.game.systems.diplomacy.conversions.is_empty());
    assert!(s.game.systems.congress.opportunities.is_empty());
    assert!(s.game.systems.diplomacy.fez_converted.contains(&(A, c[2])));
}

#[test]
fn holy_city_conversions_trigger_emergencies_but_only_spread_breaks_promises() {
    for source in ["spread", "forced", "anonymous"] {
        let (r, mut g, c) = scenario();
        let f = religions(&mut g);
        faith(&mut g, c[2], f[2], 500);
        assert_eq!(religion::majority(g.cities.get(c[2]).unwrap()), Some(f[2]));
        g.world.religions.get_mut(f[2]).unwrap().holy_city = Some(c[2]);
        diplomacy::record_diplomatic_incident(&mut g, A, C, diplomacy::PromiseKind::StopConverting);
        g.systems.diplomacy.promises.push(diplomacy::Promise {
            by: A,
            to: C,
            kind: diplomacy::PromiseKind::StopConverting,
            requested: g.turn,
            source_occurrence: 1,
            expires: 100,
            accepted: Some(true),
            accepted_turn: Some(g.turn),
            broken: None,
            offenses: 0,
            refunded: false,
        });
        let u = missionary(&mut g, A, c[2], f[1]);
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        let rng = s.game.rng.clone();
        match source {
            "forced" => religion::force_majority_by(&mut s.game, A, c[2], f[1]),
            "anonymous" => religion::force_majority(&mut s.game, c[2], f[1]),
            _ => (),
        }
        execute(
            &mut s,
            A,
            ReligionCommand::Spread {
                unit: u,
                city: c[2],
            },
        );
        assert_eq!(
            s.game.systems.diplomacy.promises[0].offenses,
            if source == "spread" { 1 } else { 0 }
        );
        assert_eq!(
            diplomacy::grievances(&s.game, C, A),
            if source == "spread" { 100 } else { 0 }
        );
        assert_eq!(diplomacy::grievances(&s.game, C, B), 0);
        let opportunities: Vec<_> = s
            .game
            .systems
            .congress
            .opportunities
            .iter()
            .filter(|o| matches!(o.kind, c6_sim::congress::EmergencyKind::Religious { .. }))
            .collect();
        assert_eq!(opportunities.len(), 1, "{source}");
        assert_eq!(
            opportunities[0].kind,
            c6_sim::congress::EmergencyKind::Religious {
                victim: C,
                aggressor: B,
                city: c[2],
                religion: f[1],
            }
        );
        assert_eq!(opportunities[0].eligible_proposers, [A, C]);
        assert_eq!(s.game.rng, rng);
        assert_same(&s, &replay(&s));
    }
}
#[test]
fn authored_defender_victory_credits_winners_owner_and_replays_gameplay_rng() {
    let (r, mut g, c) = authored_scenario("authored-theological-pressure");
    let f = religions(&mut g);
    fez(&r, &mut g, B);
    // Fight on ordinary land adjacent to C's city, where B's faith is just below majority.
    faith(&mut g, c[2], f[1], 300);
    let defender_plot = g.board.neighbors(g.cities.get(c[2]).unwrap().plot)[0];
    let attacker_plot = g
        .board
        .neighbors(defender_plot)
        .into_iter()
        .find(|p| g.board.get(*p).unwrap().city.is_none())
        .unwrap();
    let attacker = unit(&mut g, A, "apostle", attacker_plot);
    let defender = unit(&mut g, B, "apostle", defender_plot);
    {
        let u = g.units.get_mut(attacker).unwrap();
        u.religion = Some(f[0]);
        u.hp = 1;
        u.religious_strength = 110;
    }
    {
        let u = g.units.get_mut(defender).unwrap();
        u.religion = Some(f[1]);
        u.religious_strength = 130;
    }
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let mut restored = replay(&s);
    let rng = s.game.rng.clone();
    execute(
        &mut s,
        A,
        ReligionCommand::TheologicalCombat { attacker, defender },
    );
    execute(
        &mut restored,
        A,
        ReligionCommand::TheologicalCombat { attacker, defender },
    );
    assert_same(&s, &restored);
    assert!(!s.game.units.contains(attacker));
    assert!(s.game.units.contains(defender));
    assert_eq!(
        religion::majority(s.game.cities.get(c[2]).unwrap()),
        Some(f[1])
    );
    assert!(s.game.systems.diplomacy.fez_converted.contains(&(B, c[2])));
    assert!(!s.game.systems.diplomacy.fez_converted.contains(&(A, c[2])));
    assert!(
        s.game
            .players
            .get(B)
            .unwrap()
            .research
            .overflow
            .hundredths()
            >= 12000
    );
    assert_ne!(s.game.rng.gameplay, rng.gameplay);
    assert_eq!(s.game.rng.map, rng.map);
    assert_eq!(s.game.rng.policy, rng.policy);
    assert!(s.game.systems.diplomacy.conversions.is_empty());
    assert!(s.game.systems.congress.opportunities.is_empty());
}

fn stock_theological_attack(
    g: &mut Game,
    attacker_faith: ReligionId,
    defender_faith: ReligionId,
) -> (UnitId, UnitId) {
    let attacker = unit(g, A, "apostle", PlotId(52));
    let defender = unit(g, B, "missionary", PlotId(53));
    let a = g.units.get_mut(attacker).unwrap();
    a.religion = Some(attacker_faith);
    a.religious_strength = 110;
    let b = g.units.get_mut(defender).unwrap();
    b.religion = Some(defender_faith);
    b.religious_strength = 100;
    b.hp = 1;
    (attacker, defender)
}

#[test]
fn stock_theological_defeat_settles_at_the_winners_plot_with_two_pressure_sources() {
    use c6_sim::engine::{GameEvent, ResolutionPhase};
    use religion::ConversionSource;

    let boundary = PlotId(59);
    let (r, mut g, cities) = scenario_with_plots([PlotId(49), PlotId(57), boundary]);
    let f = religions(&mut g);
    let [subtraction, addition, edge] = cities;
    let c = g.cities.get_mut(subtraction).unwrap();
    c.religious_pressure = [(f[1], 250), (f[2], 400)].into();
    religion::recompute_followers(c);
    assert_eq!(religion::majority(c), None);
    faith(&mut g, addition, f[0], 300);
    faith(&mut g, edge, f[1], 300);
    fez(&r, &mut g, A);
    g.systems.environment.speed_percent = GameSpeed::Online.percent();
    let (attacker, defender) = stock_theological_attack(&mut g, f[0], f[1]);
    assert_eq!(g.board.distance(PlotId(52), boundary), Some(7));
    assert_eq!(g.board.distance(PlotId(53), boundary), Some(6));
    let rules = Arc::new(r);
    let attack = ReligionCommand::TheologicalCombat { attacker, defender };

    for blocked in [false, true] {
        let mut game = g.clone();
        if blocked {
            // A friendly military unit on a different layer counts for advance.
            unit(&mut game, A, "warrior", PlotId(53));
        }
        let mut unpublished = game.clone();
        let first_event = unpublished.flow.pending_events.len();
        religion::apply(&rules, &mut unpublished, A, attack.clone());
        let ordered: Vec<_> = unpublished
            .flow
            .pending_events
            .iter()
            .skip(first_event)
            .collect();
        if !blocked {
            assert!(
                matches!(ordered.first(), Some(GameEvent::UnitMoved { unit, from: PlotId(52), to: PlotId(53), .. }) if *unit == attacker)
            );
        }
        let conversions: Vec<_> = ordered
            .iter()
            .filter_map(|event| match event {
                GameEvent::ReligionConverted {
                    actor,
                    source: ConversionSource::TheologicalCombat,
                    city,
                    religion,
                    ..
                } => Some((*actor, *city, *religion)),
                _ => None,
            })
            .collect();
        assert_eq!(
            conversions,
            [(Some(A), subtraction, f[2]), (None, addition, f[0])]
        );
        assert!(matches!(
            ordered.last(),
            Some(GameEvent::TheologicalCombat {
                defender_killed: true,
                ..
            })
        ));

        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game,
        };
        let mut restored = replay(&sim);
        let mut rng = sim.game.rng.clone();
        rng.gameplay.below(12).unwrap();
        rng.gameplay.below(12).unwrap();
        execute(&mut sim, A, attack.clone());
        execute(&mut restored, A, attack.clone());
        assert_same(&sim, &restored);
        assert_eq!(sim.game.rng, rng);
        assert_eq!(sim.game.flow.phase, ResolutionPhase::Decisions);
        assert!(sim.game.flow.pending_events.is_empty());
        assert_eq!(
            sim.game.units.get(attacker).unwrap().plot,
            if blocked { PlotId(52) } else { PlotId(53) }
        );
        assert!(!sim.game.units.contains(defender));
        assert_eq!(
            religion::majority(sim.game.cities.get(subtraction).unwrap()),
            None
        );
        assert!(
            sim.game
                .systems
                .diplomacy
                .fez_converted
                .contains(&(A, subtraction))
        );
        assert!(
            !sim.game
                .systems
                .diplomacy
                .fez_converted
                .contains(&(A, addition))
        );
        assert!(sim.game.systems.diplomacy.conversions.is_empty());
        let pressure = &sim.game.cities.get(edge).unwrap().religious_pressure;
        if blocked {
            assert_eq!(*pressure, [(f[1], 300)].into());
        } else {
            assert_eq!(*pressure, [(f[0], 250), (f[1], 50)].into());
        }
        assert_same(&sim, &replay(&sim));
    }
}

#[test]
fn stock_theological_defeat_respects_monastic_isolation_and_citadel_of_god() {
    let (r, mut g, cities) = scenario_with_plots([PlotId(49), PlotId(57), PlotId(59)]);
    let f = religions(&mut g);
    // The defeated Missionary belongs to B, but carries C's religion.
    let (attacker, defender) = stock_theological_attack(&mut g, f[0], f[2]);
    for city in cities {
        faith(&mut g, city, f[2], 300);
    }
    for (owner, city) in [(B, cities[1]), (C, cities[2])] {
        g.players.get_mut(owner).unwrap().governors.push(Governor {
            kind: "moksha".into(),
            city: Some(city),
            established_turn: 0,
            promotions: ["citadel_of_god".into()].into(),
            ..Default::default()
        });
    }
    let rules = Arc::new(r);
    for (monastic_isolation, city_has_founded_faith) in
        [(false, true), (true, true), (false, false)]
    {
        let mut game = g.clone();
        if monastic_isolation {
            game.world
                .religions
                .get_mut(f[2])
                .unwrap()
                .beliefs
                .insert("monastic_isolation".into());
        }
        if !city_has_founded_faith {
            game.players.get_mut(B).unwrap().religion = None;
        }
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game,
        };
        execute(
            &mut sim,
            A,
            ReligionCommand::TheologicalCombat { attacker, defender },
        );
        let loss = if monastic_isolation { 300 } else { 50 };
        let pressure = |city| &sim.game.cities.get(city).unwrap().religious_pressure;
        assert_eq!(*pressure(cities[0]), [(f[0], 250), (f[2], loss)].into());
        assert_eq!(*pressure(cities[2]), [(f[2], 300)].into());
        if city_has_founded_faith {
            assert_eq!(*pressure(cities[1]), [(f[2], loss)].into());
        } else {
            assert_eq!(*pressure(cities[1]), [(f[0], 250), (f[2], loss)].into());
        }
    }
}

#[test]
fn stock_theological_attack_cost_checks_visible_adjacent_religious_zone_of_control() {
    let target = PlotId(53);
    let center = PlotId(54);
    let (r, mut g, _) = scenario_with_plots([PlotId(49), PlotId(57), center]);
    let plain = g
        .board
        .neighbors(target)
        .into_iter()
        .find(|&plot| plot != PlotId(52) && plot != center)
        .unwrap();
    let f = religions(&mut g);
    let (attacker, defender) = stock_theological_attack(&mut g, f[0], f[1]);
    g.units.get_mut(attacker).unwrap().attacks_remaining = 2;
    g.units.get_mut(defender).unwrap().hp = 100;
    let projecting_unit = unit(&mut g, C, "missionary", plain);
    let missionary = g.units.get_mut(projecting_unit).unwrap();
    missionary.religion = Some(f[2]);
    missionary.religious_strength = 100;
    let rules = Arc::new(r);

    for (source, river, visible, at_war, moves) in [
        (plain, false, true, false, 0),
        (plain, true, true, false, 3),
        (plain, false, false, false, 3),
        (plain, false, true, true, 3),
        (center, true, true, false, 0),
        (center, true, false, true, 0),
    ] {
        let mut game = g.clone();
        assert!(game.board.set_river(target, source, river));
        if !visible {
            game.players.get_mut(A).unwrap().visible.remove(&source);
        }
        game.units.get_mut(projecting_unit).unwrap().plot = source;
        if at_war {
            let enemy = if source == plain { B } else { C };
            let warrior = game.units.get_mut(projecting_unit).unwrap();
            warrior.owner = enemy;
            warrior.kind = "warrior".into();
            warrior.religion = None;
            warrior.religious_strength = 0;
            if enemy != C {
                game.players
                    .get_mut(C)
                    .unwrap()
                    .units
                    .retain(|&id| id != projecting_unit);
                game.players
                    .get_mut(enemy)
                    .unwrap()
                    .units
                    .push(projecting_unit);
            }
            game.diplomacy.relation_mut(A, enemy).at_war = true;
        }
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game,
        };
        execute(
            &mut sim,
            A,
            ReligionCommand::TheologicalCombat { attacker, defender },
        );
        let unit = sim.game.units.get(attacker).unwrap();
        assert_eq!(unit.plot, PlotId(52));
        assert_eq!(unit.attacks_remaining, 1);
        assert_eq!(unit.movement, MovementPoints::from_whole(moves));
        assert!(sim.game.units.contains(defender));
    }
}

#[test]
fn stock_martyr_uses_the_death_plot_and_draws_only_for_a_free_relic_slot() {
    use c6_sim::{
        culture::{self, WorkKind},
        rng::Rng,
    };

    let (r, mut g, [_, capital, _]) = scenario_with_plots([PlotId(49), PlotId(57), PlotId(59)]);
    let f = religions(&mut g);
    let (attacker, defender) = stock_theological_attack(&mut g, f[0], f[1]);
    g.units
        .get_mut(defender)
        .unwrap()
        .promotions
        .insert("martyr".into());
    let temple_plot = PlotId(54);
    let holy_site = g.districts.insert(District {
        city: capital,
        kind: DistrictKind::HolySite,
        plot: temple_plot,
        buildings: ["shrine".into(), "temple".into()].into(),
        ..Default::default()
    });
    let city = g.cities.get_mut(capital).unwrap();
    city.districts.push(holy_site);
    city.territory.insert(temple_plot);
    let plot = g.board.get_mut(temple_plot).unwrap();
    plot.district = Some(holy_site);
    plot.owner = Some(B);
    g.districts
        .get_mut(holy_site)
        .unwrap()
        .buildings
        .set_pillaged("temple", true);
    g.rng.gameplay = Rng::stock_gameplay(0);
    let rules = Arc::new(r);
    for full in [false, true] {
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game: g.clone(),
        };
        if full {
            assert!(culture::create_relic(&mut sim.game, B, Some(capital)));
            assert!(culture::create_relic(&mut sim.game, B, Some(capital)));
        }
        let mut expected_rng = sim.game.rng.clone();
        expected_rng.gameplay = Rng::stock_gameplay(if full { 3554416254 } else { 2802067423 });
        execute(
            &mut sim,
            A,
            ReligionCommand::TheologicalCombat { attacker, defender },
        );
        assert_eq!(sim.game.rng, expected_rng);
        assert!(!sim.game.units.contains(defender));
        assert_eq!(sim.game.units.get(attacker).unwrap().plot, PlotId(53));
        let works = &sim.game.systems.culture.works;
        if full {
            assert_eq!(works.len(), 2);
        } else {
            assert_eq!(works.len(), 1);
            assert_eq!(works[0].kind, WorkKind::Relic);
            assert_eq!(works[0].origin, B);
            assert_eq!(works[0].name, "Tooth of the Prophet");
            let slot = works[0].location.slot().unwrap();
            assert_eq!(slot.city, capital);
            assert_eq!(slot.building, "temple");
        }
    }
}
#[test]
fn loss_and_regain_of_fez_cannot_replay_an_earned_conversion() {
    let (r, mut g, c) = scenario();
    let f = religions(&mut g);
    let cs = fez(&r, &mut g, A);
    let u = missionary(&mut g, A, c[2], f[1]);
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    execute(
        &mut s,
        A,
        ReligionCommand::Spread {
            unit: u,
            city: c[2],
        },
    );
    let reward = s.game.players.get(A).unwrap().research.overflow;
    assert_eq!(reward, 12000);
    s.game.players.get_mut(A).unwrap().envoys.remove(&cs);
    let city = s.game.cities.get_mut(c[2]).unwrap();
    city.religious_pressure.insert(f[2], 3000);
    religion::recompute_followers(city);
    assert_eq!(religion::majority(city), Some(f[2]));
    let u = missionary(&mut s.game, A, c[2], f[1]);
    execute(
        &mut s,
        A,
        ReligionCommand::Spread {
            unit: u,
            city: c[2],
        },
    );
    s.game.players.get_mut(A).unwrap().envoys.insert(cs, 3);
    let city = s.game.cities.get_mut(c[2]).unwrap();
    city.religious_pressure.insert(f[2], 4500);
    religion::recompute_followers(city);
    assert_eq!(religion::majority(city), Some(f[2]));
    let u = missionary(&mut s.game, A, c[2], f[1]);
    let mut restored = replay(&s);
    execute(
        &mut s,
        A,
        ReligionCommand::Spread {
            unit: u,
            city: c[2],
        },
    );
    execute(
        &mut restored,
        A,
        ReligionCommand::Spread {
            unit: u,
            city: c[2],
        },
    );
    assert_same(&s, &restored);
    assert_eq!(
        religion::majority(s.game.cities.get(c[2]).unwrap()),
        Some(f[1])
    );
    assert_eq!(s.game.players.get(A).unwrap().research.overflow, reward);
}

#[test]
fn stock_initiation_rewards_return_after_full_heresy_eviction() {
    let (rules, mut game, cities) = scenario();
    let [_, faith, heresy] = religions(&mut game);
    fez(&rules, &mut game, A);
    let actor = game.players.get_mut(A).unwrap();
    actor.civilization = "spain".into();
    actor.leader = "philip_ii".into();
    let city = cities[0];
    let plot = game.cities.get(city).unwrap().plot;
    let gold = game.players.get(A).unwrap().gold.cents();
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let spread = |sim: &mut Simulator| {
        let id = unit(&mut sim.game, A, "apostle", plot);
        let apostle = sim.game.units.get_mut(id).unwrap();
        apostle.religion = Some(faith);
        apostle.religious_strength = 500;
        apostle.charges = 1;
        apostle.promotions.insert("indulgence_vendor".into());
        execute(sim, A, ReligionCommand::Spread { unit: id, city });
        assert!(!sim.game.units.contains(id));
    };
    spread(&mut sim);
    assert_eq!(sim.game.players.get(A).unwrap().research.overflow, 12000);
    assert_eq!(sim.game.players.get(A).unwrap().gold.cents(), gold + 10000);
    let inquisitor = unit(&mut sim.game, A, "inquisitor", plot);
    let state = sim.game.units.get_mut(inquisitor).unwrap();
    state.religion = Some(heresy);
    state.religious_strength = 75;
    state.charges = 1;
    execute(
        &mut sim,
        A,
        ReligionCommand::RemoveHeresy {
            unit: inquisitor,
            city,
        },
    );
    let after = sim.game.cities.get(city).unwrap();
    assert!(!after.religious_pressure.contains_key(&faith));
    assert!(
        !after
            .religion_status
            .as_ref()
            .unwrap()
            .initiated
            .contains(&faith)
    );
    let rng = sim.game.rng.clone();
    let mut restored = replay(&sim);
    spread(&mut sim);
    spread(&mut restored);
    assert_same(&sim, &restored);
    assert_eq!(sim.game.players.get(A).unwrap().research.overflow, 24000);
    assert_eq!(sim.game.players.get(A).unwrap().gold.cents(), gold + 20000);
    assert_eq!(sim.game.rng, rng);
    for other in &cities[1..] {
        assert!(
            sim.game
                .cities
                .get(*other)
                .unwrap()
                .religious_pressure
                .is_empty()
        );
    }
}

#[test]
fn condemnation_preserves_surviving_faith_rewards_without_fez_or_spread() {
    let (r, mut g, c) = scenario();
    let f = religions(&mut g);
    fez(&r, &mut g, A);
    {
        let city = g.cities.get_mut(c[0]).unwrap();
        city.religious_pressure = [(f[1], 600), (f[2], 200)].into();
        religion::recompute_followers(city);
    }
    assert_eq!(religion::majority(g.cities.get(c[0]).unwrap()), None);
    g.world.religions.get_mut(f[2]).unwrap().holy_city = Some(c[0]);
    faith(&mut g, c[1], f[2], 200);
    let plot = PlotId(87);
    for (city, distance) in [(c[0], 6), (c[1], 7)] {
        assert_eq!(
            g.board.distance(g.cities.get(city).unwrap().plot, plot),
            Some(distance)
        );
    }
    let military = unit(&mut g, A, "warrior", plot);
    let religious = unit(&mut g, C, "missionary", plot);
    g.units.get_mut(religious).unwrap().religion = Some(f[2]);
    g.diplomacy.relation_mut(A, C).at_war = true;
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let mut restored = replay(&s);
    let rng = s.game.rng.clone();
    execute(
        &mut s,
        A,
        ReligionCommand::Condemn {
            military,
            religious,
        },
    );
    execute(
        &mut restored,
        A,
        ReligionCommand::Condemn {
            military,
            religious,
        },
    );
    assert_same(&s, &restored);
    assert_eq!(
        s.game.cities.get(c[0]).unwrap().religious_pressure[&f[2]],
        75
    );
    assert_eq!(
        s.game.cities.get(c[1]).unwrap().religious_pressure[&f[2]],
        200
    );
    assert_eq!(
        religion::majority(s.game.cities.get(c[0]).unwrap()),
        Some(f[1])
    );
    assert_eq!(s.game.players.get(B).unwrap().era_score, 2);
    assert!(!s.game.systems.diplomacy.fez_converted.contains(&(A, c[0])));
    assert_eq!(s.game.players.get(A).unwrap().research.overflow, 0);
    assert!(s.game.systems.diplomacy.conversions.is_empty());
    assert!(s.game.systems.congress.opportunities.is_empty());
    assert_eq!(s.game.rng, rng);
}

#[test]
fn god_of_war_scales_faith_on_unit_defeat() {
    for (speed_percent, reward_q8) in [
        (0, 1920),
        (GameSpeed::Quick.percent(), 1285),
        (GameSpeed::Epic.percent(), 2880),
    ] {
        let (r, mut g, c) = scenario();
        g.systems.environment.speed_percent = speed_percent;
        g.players.get_mut(A).unwrap().pantheon = Some("god_of_war".into());
        g.diplomacy.relation_mut(A, C).at_war = true;
        let [holy_site, attacker_plot, defender_plot, ..] =
            g.board.neighbors(g.cities.get(c[0]).unwrap().plot)[..]
        else {
            panic!("The city needs three neighbors");
        };
        let district = g.districts.insert(District {
            city: c[0],
            kind: DistrictKind::HolySite,
            plot: holy_site,
            ..Default::default()
        });
        g.cities.get_mut(c[0]).unwrap().districts.push(district);
        g.cities.get_mut(c[0]).unwrap().territory.insert(holy_site);
        let tile = g.board.get_mut(holy_site).unwrap();
        tile.district = Some(district);
        tile.owner = Some(A);
        let attacker = unit(&mut g, A, "archer", attacker_plot);
        let defender = unit(&mut g, C, "archer", defender_plot);
        g.units.get_mut(defender).unwrap().hp = 1;
        let [a_faith, c_faith] = [A, C].map(|p| g.players.get(p).unwrap().faith.raw_q8());
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };

        s.execute(
            A,
            Command::Attack {
                mode: c6_sim::engine::AttackMode::Ranged,
                attacker,
                target: c6_sim::engine::AttackTarget::Unit(defender),
            },
        )
        .unwrap();

        assert!(!s.game.units.contains(defender));
        assert_eq!(
            s.game.players.get(A).unwrap().faith.raw_q8(),
            a_faith + reward_q8
        );
        assert_eq!(s.game.players.get(C).unwrap().faith.raw_q8(), c_faith);
    }
}

#[test]
fn existing_taxis_combat_pressure_uses_shared_transition_kernel() {
    let (r, mut g, c) = scenario();
    let f = religions(&mut g);
    fez(&r, &mut g, A);
    g.players.get_mut(A).unwrap().civilization = "byzantium".into();
    g.players.get_mut(A).unwrap().leader = "basil_ii".into();
    faith(&mut g, c[2], f[0], 300);
    g.diplomacy.relation_mut(A, C).at_war = true;
    let defender_plot = g.board.neighbors(g.cities.get(c[2]).unwrap().plot)[0];
    let attacker_plot = g
        .board
        .neighbors(defender_plot)
        .into_iter()
        .find(|p| g.board.get(*p).unwrap().city.is_none())
        .unwrap();
    let attacker = unit(&mut g, A, "warrior", attacker_plot);
    let defender = unit(&mut g, C, "scout", defender_plot);
    g.units.get_mut(defender).unwrap().hp = 1;
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let mut restored = replay(&s);
    for state in [&mut s, &mut restored] {
        state
            .execute(
                A,
                Command::Attack {
                    mode: c6_sim::engine::AttackMode::Melee,
                    attacker,
                    target: c6_sim::engine::AttackTarget::Unit(defender),
                },
            )
            .unwrap();
    }
    assert_same(&s, &restored);
    assert!(!s.game.units.contains(defender));
    assert_eq!(
        religion::majority(s.game.cities.get(c[2]).unwrap()),
        Some(f[0])
    );
    assert!(s.game.systems.diplomacy.fez_converted.contains(&(A, c[2])));
    assert!(
        s.game.systems.environment.historic_moments[&A]
            .contains(&format!("religion-conversion-war:{}", c[2].0))
    );
    assert!(s.game.systems.diplomacy.conversions.is_empty());
    assert!(s.game.systems.congress.opportunities.is_empty());
}

#[test]
fn follower_ties_use_the_last_pressure_bucket_after_snapshot_and_depletion() {
    let (rules, mut game, [_, _, city]) = scenario();
    let [first_id, later_id, _] = religions(&mut game);
    game.cities.get_mut(city).unwrap().population = 1;
    religion::add_pressure(&mut game, city, later_id, 50);
    assert_eq!(
        religion::majority(game.cities.get(city).unwrap()),
        Some(later_id)
    );

    religion::add_pressure(&mut game, city, first_id, 50);
    let state = game.cities.get(city).unwrap();
    assert_eq!(state.religious_pressure_order, [later_id, first_id]);
    assert_eq!(religion::majority(state), Some(first_id));

    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let mut resumed = replay(&sim);
    assert_eq!(
        resumed
            .game
            .cities
            .get(city)
            .unwrap()
            .religious_pressure_order,
        [later_id, first_id]
    );

    let depleted = resumed.game.cities.get_mut(city).unwrap();
    depleted.religious_pressure.insert(later_id, 0);
    religion::recompute_followers(depleted);
    religion::add_pressure(&mut resumed.game, city, later_id, 50);
    let state = resumed.game.cities.get(city).unwrap();
    assert_eq!(state.religious_pressure_order, [later_id, first_id]);
    assert_eq!(religion::majority(state), Some(first_id));

    let mut old_city = serde_json::to_value(state).unwrap();
    old_city
        .as_object_mut()
        .unwrap()
        .remove("religious_pressure_order");
    let mut old_city: City = serde_json::from_value(old_city).unwrap();
    religion::recompute_followers(&mut old_city);
    assert_eq!(old_city.religious_pressure_order, [first_id, later_id]);
    assert_eq!(religion::majority(&old_city), Some(later_id));
}

#[test]
fn authored_passive_city_pressure_preserves_fractional_carry() {
    let (rules, mut game, [source, target, second_source]) =
        authored_scenario("authored-passive-pressure");
    let [low_id, high_id, _] = religions(&mut game);
    faith(&mut game, source, high_id, 6000);
    faith(&mut game, second_source, low_id, 6000);

    for (speed, expected) in [
        (GameSpeed::Online, 6),
        (GameSpeed::Standard, 3),
        (GameSpeed::Epic, 2),
        (GameSpeed::Marathon, 1),
    ] {
        let mut game = game.clone();
        game.systems.environment.speed_percent = speed.percent();
        for _ in 0..3 {
            for actor in [B, A] {
                religion::on_player_turn(&rules, &mut game, actor);
            }
        }
        let state = game.cities.get(target).unwrap();
        assert_eq!(state.religious_pressure_order, [high_id, low_id]);
        assert_eq!(
            state.religious_pressure,
            [(low_id, expected), (high_id, expected)].into()
        );
    }

    game.systems.environment.speed_percent = GameSpeed::Quick.percent();
    for actor in [B, A] {
        religion::on_player_turn(&rules, &mut game, actor);
    }
    assert_eq!(
        game.cities.get(target).unwrap().religious_pressure[&high_id],
        1
    );
    assert_ne!(
        game.systems.religion.city_pressure_remainder[&target][&high_id],
        0
    );
    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let mut resumed = replay(&sim);
    for _ in 0..66 {
        for actor in [B, A] {
            religion::on_player_turn(&resumed.rules, &mut resumed.game, actor);
        }
    }
    let state = resumed.game.cities.get(target).unwrap();
    assert_eq!(
        state.religious_pressure,
        [(low_id, 100), (high_id, 100)].into()
    );
    assert!(
        !resumed
            .game
            .systems
            .religion
            .city_pressure_remainder
            .contains_key(&target)
    );
}

#[test]
fn stock_passive_city_pressure_accumulates_each_speed_scaled_q8_addition() {
    let (rules, mut game, [source, target, _]) = scenario();
    let [faith, _, _] = religions(&mut game);
    religion::add_pressure(&mut game, source, faith, 6000);
    let mut holy_site = game.clone();
    let site = holy_site.districts.insert(District {
        city: source,
        kind: DistrictKind::HolySite,
        pillaged: true,
        ..Default::default()
    });
    holy_site
        .cities
        .get_mut(source)
        .unwrap()
        .districts
        .push(site);
    let mut stonehenge = game.clone();
    stonehenge.world.wonders.insert("stonehenge".into(), source);
    stonehenge
        .world
        .pillaged_wonders
        .insert("stonehenge".into());
    let mut jerusalem_stonehenge = stonehenge.clone();
    let jerusalem = jerusalem_stonehenge.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    jerusalem_stonehenge.systems.diplomacy.city_states.insert(
        jerusalem,
        CityState {
            identity: CityStateIdentity::Jerusalem,
            category: CityStateCategory::Religious,
            quests: Default::default(),
        },
    );
    jerusalem_stonehenge
        .players
        .get_mut(A)
        .unwrap()
        .envoys
        .insert(jerusalem, 3);
    let mut holy_city = game.clone();
    holy_city.world.religions.get_mut(faith).unwrap().holy_city = Some(source);
    for (speed, expected) in [
        (GameSpeed::Online, [512, 1024, 2048]),
        (GameSpeed::Quick, [382, 764, 1528]),
        (GameSpeed::Standard, [256, 512, 1024]),
        (GameSpeed::Epic, [170, 341, 682]),
        (GameSpeed::Marathon, [85, 170, 341]),
    ] {
        for (mut game, per_activation) in [
            game.clone(),
            holy_site.clone(),
            stonehenge.clone(),
            holy_city.clone(),
            jerusalem_stonehenge.clone(),
        ]
        .into_iter()
        .zip([
            expected[0],
            expected[1],
            expected[1],
            expected[2],
            expected[2],
        ]) {
            game.systems.environment.speed_percent = speed.percent();
            for activation in 1..=3 {
                religion::on_player_turn(&rules, &mut game, A);
                assert_eq!(
                    raw_pressure(&game, target, faith),
                    activation * per_activation
                );
            }
            assert!(game.systems.religion.fractional_pressure.is_empty());
            assert!(game.systems.religion.city_pressure_remainder.is_empty());
        }
    }
}

#[test]
fn stock_snapshot_folds_legacy_passive_pressure_into_followers_once() {
    let (rules, mut game, [_, target, _]) = scenario();
    let [faith, _, _] = religions(&mut game);
    game.systems.environment.speed_percent = GameSpeed::Epic.percent();
    game.cities.get_mut(target).unwrap().population = 1;
    religion::add_pressure(&mut game, target, faith, 49);
    game.cities
        .get_mut(target)
        .unwrap()
        .religious_pressure_subunits
        .insert(faith, 255);
    let mut saved = Simulator::new(Arc::new(rules), game).unwrap();
    let legacy = &mut saved.game.systems.religion;
    legacy
        .fractional_pressure
        .insert(target, [(faith, 66)].into());
    legacy
        .city_pressure_remainder
        .insert(target, [(faith, 100)].into());
    assert_eq!(
        religion::majority(saved.game.cities.get(target).unwrap()),
        None
    );

    let restored = replay(&saved);
    let city = restored.game.cities.get(target).unwrap();
    assert_eq!(city.religious_pressure[&faith], 50);
    assert_eq!(city.religious_pressure_subunits[&faith], 169);
    assert_eq!(religion::majority(city), Some(faith));
    let state = &restored.game.systems.religion;
    assert!(state.fractional_pressure.is_empty());
    assert!(state.city_pressure_remainder.is_empty());
    assert_eq!(state.last_majority[&target], faith);
    assert!(
        city.religion_status
            .as_ref()
            .unwrap()
            .initiated
            .contains(&faith)
    );
    assert!(!state.converted.contains(&(faith, target)));
    assert_eq!(
        restored.game.systems.environment.historic_moments,
        saved.game.systems.environment.historic_moments
    );
    assert_same(&restored, &replay(&restored));
}

#[test]
fn passive_spread_visits_new_majorities_in_source_seat_order() {
    for (plots, founder, source_index, relay_index, expected) in [
        ([PlotId(24), PlotId(29), PlotId(35)], A, 0, 1, 1),
        ([PlotId(29), PlotId(24), PlotId(35)], B, 1, 0, 0),
    ] {
        let (rules, mut game, cities) = scenario_with_plots(plots);
        let source = cities[source_index];
        let relay = cities[relay_index];
        let target = cities[2];
        let faith = game.world.religions.insert(Religion {
            founder,
            holy_city: Some(source),
            ..Default::default()
        });
        game.players.get_mut(founder).unwrap().religion = Some(faith);
        game.cities.get_mut(relay).unwrap().population = 1;
        game.cities.get_mut(relay).unwrap().food = FoodBank::default();
        religion::add_pressure(&mut game, source, faith, 6000);
        religion::add_pressure(&mut game, relay, faith, 48);

        assert_eq!(religion::majority(game.cities.get(relay).unwrap()), None);
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        let mut resumed = replay(&sim);
        for candidate in [&mut sim, &mut resumed] {
            loop {
                assert_eq!(
                    religion::majority(candidate.game.cities.get(relay).unwrap()),
                    None
                );
                assert!(
                    !candidate
                        .game
                        .cities
                        .get(target)
                        .unwrap()
                        .religious_pressure
                        .contains_key(&faith)
                );
                end(candidate);
                if candidate.game.active_player == founder {
                    break;
                }
            }
            assert_eq!(
                religion::majority(candidate.game.cities.get(relay).unwrap()),
                Some(faith)
            );
            let target = candidate.game.cities.get(target).unwrap();
            assert_eq!(
                target.religious_pressure.get(&faith).copied().unwrap_or(0),
                expected
            );
        }
        assert_same(&sim, &resumed);
    }
}

#[test]
fn passive_trade_pressure_crosses_city_range_on_each_founder_activation() {
    let plots = [PlotId(24), PlotId(29), PlotId(35)];
    let (rules, mut game, [origin, _, destination]) = scenario_with_plots(plots);
    let [outgoing, _, returning] = religions(&mut game);
    religion::add_pressure(&mut game, origin, outgoing, 6000);
    religion::add_pressure(&mut game, destination, returning, 6000);
    let itinerary = c6_sim::trade::find_itinerary(&rules, &game, A, origin, destination).unwrap();
    let trader = unit(&mut game, A, "trader", plots[0]);
    let route = game.trade_routes.insert(TradeRoute {
        owner: A,
        origin,
        destination,
        trader,
        path: itinerary.path,
        path_domains: itinerary.domains,
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    });

    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let imports = |game: &Game| {
        [(origin, returning), (destination, outgoing)]
            .map(|(city, religion)| raw_pressure(game, city, religion))
    };

    end(&mut sim);
    assert_eq!(sim.game.active_player, B);
    assert_eq!(imports(&sim.game), [0, 0]);
    end(&mut sim);
    assert_eq!(sim.game.active_player, C);
    assert_eq!(sim.game.trade_routes.get(route).unwrap().path_index, 1);
    assert_eq!(imports(&sim.game), [128, 0]);
    end(&mut sim);
    let free_cities = sim.game.active_player;
    assert_eq!(
        sim.game.players.get(free_cities).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(imports(&sim.game), [128, 0]);
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, A);
    assert_eq!(sim.game.trade_routes.get(route).unwrap().path_index, 1);
    assert_eq!(imports(&sim.game), [128, 256]);
    end(&mut sim);
    end(&mut sim);
    assert_eq!(sim.game.active_player, C);
    assert_eq!(sim.game.trade_routes.get(route).unwrap().path_index, 2);
    assert_eq!(imports(&sim.game), [256, 256]);
}

#[test]
fn stock_reverse_trade_pressure_establishes_majority_before_the_next_source() {
    let plots = [PlotId(24), PlotId(35), PlotId(95)];
    let (rules, mut game, [source, origin, relay_target]) = scenario_with_plots(plots);
    let [faith, _, _] = religions(&mut game);
    game.systems.environment.speed_percent = GameSpeed::Marathon.percent();
    assert!(game.board.distance(plots[0], plots[1]).unwrap() > 10);
    assert!(game.board.distance(plots[0], plots[2]).unwrap() > 10);
    assert!(game.board.distance(plots[1], plots[2]).unwrap() <= 10);
    religion::add_pressure(&mut game, source, faith, 6000);
    game.cities.get_mut(origin).unwrap().population = 1;
    religion::add_pressure(&mut game, origin, faith, 49);
    game.cities
        .get_mut(origin)
        .unwrap()
        .religious_pressure_subunits
        .insert(faith, 192);
    assert_eq!(religion::majority(game.cities.get(origin).unwrap()), None);

    let add_route = |game: &mut Game, owner, origin, destination| {
        let itinerary =
            c6_sim::trade::find_itinerary(&rules, game, owner, origin, destination).unwrap();
        let plot = game.cities.get(origin).unwrap().plot;
        let trader = unit(game, owner, "trader", plot);
        game.trade_routes.insert(TradeRoute {
            owner,
            origin,
            destination,
            trader,
            path: itinerary.path,
            path_domains: itinerary.domains,
            path_index: 0,
            returning: false,
            elapsed_turns: 0,
            started_turn: None,
        });
    };
    for _ in 0..2 {
        add_route(&mut game, B, origin, source);
    }

    let mut reciprocal = game.clone();
    add_route(&mut reciprocal, A, source, origin);

    religion::on_player_turn(&rules, &mut game, A);
    assert_eq!(raw_pressure(&game, origin, faith), 50 * 256 + 64);
    assert_eq!(
        religion::majority(game.cities.get(origin).unwrap()),
        Some(faith)
    );
    assert_eq!(raw_pressure(&game, relay_target, faith), 85);
    religion::on_player_turn(&rules, &mut reciprocal, A);
    assert_eq!(raw_pressure(&reciprocal, origin, faith), 51 * 256 + 64);
}

#[test]
fn scripture_uses_the_source_owners_founded_religion_and_printing() {
    let (rules, mut game, [_, source, target]) = scenario();
    let [spread, source_owner_faith, _] = religions(&mut game);
    game.systems.environment.speed_percent = GameSpeed::Epic.percent();
    game.world.religions.get_mut(spread).unwrap().holy_city = Some(source);
    faith(&mut game, source, spread, 6_000);
    game.players
        .get_mut(B)
        .unwrap()
        .technologies
        .insert("printing".into());

    let mut source_scripture = game.clone();
    source_scripture
        .world
        .religions
        .get_mut(source_owner_faith)
        .unwrap()
        .beliefs
        .insert("scripture".into());
    game.world
        .religions
        .get_mut(spread)
        .unwrap()
        .beliefs
        .insert("scripture".into());
    for (mut game, expected) in [(source_scripture, 1024), (game, 682)] {
        religion::on_player_turn(&rules, &mut game, A);
        assert_eq!(raw_pressure(&game, target, spread), expected);
    }
}

#[test]
fn religious_alliance_blocks_pressure_between_majority_faiths() {
    use c6_sim::diplomacy::{Alliance, AllianceKind};

    let (rules, mut game, [source, secular, recipient]) = scenario();
    let [spread, allied, _] = religions(&mut game);
    faith(&mut game, source, spread, 6_000);
    faith(&mut game, recipient, allied, 6_000);
    let mut alliance = game.clone();
    alliance.systems.diplomacy.alliances.insert(
        Diplomacy::key(A, B),
        Alliance {
            a: A,
            b: B,
            kind: AllianceKind::Religious,
            experience: 24_000,
            until: game.turn + 10,
            boost_elapsed: 0,
        },
    );

    religion::on_player_turn(&rules, &mut game, A);
    religion::on_player_turn(&rules, &mut alliance, A);
    assert_eq!(
        game.cities.get(recipient).unwrap().religious_pressure[&spread],
        1
    );
    assert!(
        !alliance
            .cities
            .get(recipient)
            .unwrap()
            .religious_pressure
            .contains_key(&spread)
    );
    assert_eq!(
        alliance.cities.get(secular).unwrap().religious_pressure[&spread],
        1
    );
    assert_eq!(
        diplomacy::alliance_religious_pressure_percent(&alliance, A, secular),
        20
    );
    assert_eq!(
        diplomacy::alliance_religious_pressure_percent(&alliance, A, recipient),
        0
    );
}
