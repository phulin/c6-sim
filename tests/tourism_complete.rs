use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    culture::{self, ArtKind, Slot, Work, WorkKind},
    diplomacy::{Terms, Treaty},
    engine::{grant_research, transfer_city},
    hex::{Board, Hex},
    ids::*,
    model::*,
    modifier::{
        Operation, RecipientCondition, RecipientKind, Rule, TourismPolicyModifier,
        TourismPolicyScope, Value,
    },
    ordinary_content::{PolicyEffect, TourismSource, WonderEffect, tourism_percent},
    query,
    research::{self, ResearchKind::Civic},
    rock_bands::{self, Command, Promotion},
    rules::{FlightTourismSource, Ruleset},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility::world_rankings::WorldRankings,
};
fn fixture() -> (c6_sim::rules::Ruleset, Game, CityId, CityId) {
    fixture_in(GameConfig::default())
}

fn fixture_in(config: GameConfig) -> (c6_sim::rules::Ruleset, Game, CityId, CityId) {
    let mut r = stock_ruleset();
    rock_bands::install_rules(&mut r);
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..config
        },
    )
    .unwrap();
    let mut cities = vec![];
    for actor in [PlayerId(0), PlayerId(1)] {
        let plot = PlotId(100 + actor.0 * 10);
        let c = g.cities.insert(City {
            owner: actor,
            founder: actor,
            plot,
            population: 5,
            loyalty: 100,
            territory: [plot].into(),
            ..City::default()
        });
        let p = g.players.get_mut(actor).unwrap();
        p.cities.push(c);
        p.capital = Some(c);
        p.met.extend([PlayerId(0), PlayerId(1), PlayerId(2)]);
        g.board.get_mut(plot).unwrap().owner = Some(actor);
        g.board.get_mut(plot).unwrap().city = Some(c);
        cities.push(c);
    }
    (r, g, cities[0], cities[1])
}
fn rankings(rules: &Ruleset, game: &Game, active_player: PlayerId) -> WorldRankings {
    let mut sim = c6_sim::Simulator {
        rules: rules.clone().into(),
        game: game.clone(),
    };
    sim.game.active_player = active_player;
    sim.player_view().unwrap().world_rankings().unwrap()
}

fn tourist_totals(rules: &Ruleset, game: &Game) -> Vec<(PlayerId, u32, u32)> {
    rankings(rules, game, game.active_player)
        .civilizations
        .into_iter()
        .map(|(id, progress)| {
            let culture = progress.culture.unwrap();
            (id, culture.domestic_tourists, culture.visiting_tourists)
        })
        .collect()
}

fn work(
    city: CityId,
    building: &str,
    index: u8,
    kind: WorkKind,
    creator: &str,
    origin: PlayerId,
) -> Work {
    Work {
        name: format!("{creator}-{index}"),
        creator: creator.into(),
        kind,
        era: Era::Ancient,
        origin,
        location: Slot {
            city,
            building: building.into(),
            index,
        }
        .into(),
    }
}
fn district(g: &mut Game, city: CityId, kind: DistrictKind, plot: PlotId, buildings: &[&str]) {
    let id = g.districts.insert(District {
        city,
        kind,
        plot,
        buildings: buildings.iter().map(|x| (*x).into()).collect(),
        ..District::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(id);
    g.cities.get_mut(city).unwrap().territory.insert(plot);
    let owner = g.cities.get(city).unwrap().owner;
    let p = g.board.get_mut(plot).unwrap();
    p.owner = Some(owner);
    p.district = Some(id);
}

fn grant_open_borders(game: &mut Game, from: PlayerId, to: PlayerId) {
    game.systems.diplomacy.treaties.push(Treaty {
        agreement: 0,
        from,
        to,
        terms: Terms {
            open_borders: true,
            ..Terms::default()
        },
        until: game.turn + 1,
    });
}

#[test]
fn stock_tourism_open_borders_require_a_grant_from_the_destination() {
    let (rules, mut game, home, away) = fixture();
    let (actor, target) = (PlayerId(0), PlayerId(1));
    game.world.wonders.insert("pyramids".into(), home);
    game.world.wonders.insert("hanging_gardens".into(), away);
    let pressure = |game: &Game| {
        (
            culture::tourism_to(&rules, game, actor, target),
            culture::tourism_to(&rules, game, target, actor),
        )
    };
    assert!(c6_sim::diplomacy::has_open_borders(
        &rules, &game, target, actor
    ));
    assert_eq!(pressure(&game), (200, 200));
    game.diplomacy.relation_mut(actor, target).friendship = true;
    assert_eq!(pressure(&game), (200, 200));
    grant_open_borders(&mut game, actor, target);
    assert_eq!(pressure(&game), (200, 250));
    grant_open_borders(&mut game, target, actor);
    assert_eq!(pressure(&game), (250, 250));
    game.diplomacy.relation_mut(actor, target).alliance = true;
    assert_eq!(pressure(&game), (250, 250));
    game.turn += 1;
    assert_eq!(pressure(&game), (250, 250));
    game.diplomacy.relation_mut(actor, target).alliance = false;
    assert_eq!(pressure(&game), (200, 200));
}

#[test]
fn stock_pressure_truncates_each_nominal_city_source_before_combining_cities() {
    let (rules, mut game, home, _) = fixture();
    let (actor, target) = (PlayerId(0), PlayerId(1));
    let plot = PlotId(120);
    let second = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        territory: [plot].into(),
        ..City::default()
    });
    let player = game.players.get_mut(actor).unwrap();
    player.cities.push(second);
    player.technologies.insert("computers".into());
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(actor);
    tile.city = Some(second);
    game.world.wonders.insert("pyramids".into(), home);
    game.world.wonders.insert("hanging_gardens".into(), second);
    assert_eq!(culture::tourism_with_rules(&rules, &game, actor), 500);
    assert_eq!(
        culture::tourism_to_with_rules(&rules, &game, actor, target),
        400
    );
}

#[test]
fn fractional_stock_pressure_survives_save_and_carries_into_visit_settlement() {
    let (rules, mut game, home, _) = fixture();
    let (actor, target) = (PlayerId(0), PlayerId(1));
    game.players.get_mut(target).unwrap().government = "democracy".into();
    game.world.wonders.insert("pyramids".into(), home);
    let threshold = culture::tourist_threshold(&game);
    culture::record_culture(&mut game, target, 10_000);
    culture::accrue_tourism(&mut game, actor, target, threshold - 319);
    let query = |game: &Game| culture::tourism_to_with_rules(&rules, game, actor, target);
    assert_eq!(query(&game), 159); // 2 Tourism × 80% = 409/256 after Q8 truncation.
    culture::on_player_turn(&rules, &mut game, actor);
    assert_eq!(
        game.systems.culture.tourism_by_target[&actor][&target],
        threshold - 160
    );
    assert_eq!(
        game.systems.culture.tourism_remainder_by_target[&actor][&target],
        49
    );
    let snapshot = serde_json::to_string(&game).unwrap();
    let mut restored: Game = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(query(&restored), 159);
    assert_eq!(culture::visiting_tourists(&restored, actor), 0);
    culture::on_player_turn(&rules, &mut restored, actor);
    assert_eq!(
        restored.systems.culture.tourism_by_target[&actor][&target],
        threshold
    );
    assert_eq!(
        restored.systems.culture.tourism_remainder_by_target[&actor][&target],
        34
    );
    assert_eq!(culture::visiting_tourists(&restored, actor), 1);

    let mut legacy: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    legacy["systems"]["culture"]
        .as_object_mut()
        .unwrap()
        .remove("tourism_remainder_by_target");
    let mut legacy: Game = serde_json::from_value(legacy).unwrap();
    culture::on_player_turn(&rules, &mut legacy, actor);
    assert_eq!(
        legacy.systems.culture.tourism_by_target[&actor][&target],
        threshold - 1
    );
    assert_eq!(culture::visiting_tourists(&legacy, actor), 0);

    culture::accrue_tourism(&mut restored, actor, target, i64::MAX);
    assert_eq!(
        restored.systems.culture.tourism_by_target[&actor][&target],
        i64::MAX
    );
    assert!(
        !restored
            .systems
            .culture
            .tourism_remainder_by_target
            .contains_key(&actor)
    );
}

#[test]
fn space_tourism_reduces_recurring_pressure_towards_the_policy_owner() {
    let (rules, mut game, home, away) = fixture();
    let [actor, target, third] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    let key = "future_counter_culture";
    for (player, government) in [(actor, "democracy"), (target, "communism")] {
        let p = game.players.get_mut(player).unwrap();
        p.government = government.into();
        p.government_history = c6_sim::government::initial_history(government);
        p.last_adopted_government_by_tier =
            c6_sim::government::initial_tier_history(&rules, government);
    }
    game.world.wonders.insert("pyramids".into(), home);
    game.world.wonders.insert("hanging_gardens".into(), away);
    grant_open_borders(&mut game, target, actor);
    let recurring = |rules: &Ruleset, game: &Game, from, to| {
        culture::tourism_to_with_rules(rules, game, from, to)
    };
    let base = i64::from(culture::tourism_with_rules(&rules, &game, actor));
    let reverse = recurring(&rules, &game, target, actor);
    let to_third = recurring(&rules, &game, actor, third);
    assert_eq!(base, 200);
    assert!(reverse > 0 && to_third > 0);
    // +25 for open borders and -40 for a different advanced government.
    assert_eq!(recurring(&rules, &game, actor, target), 169);

    let mut sim = c6_sim::Simulator {
        rules: std::sync::Arc::new(rules),
        game,
    };
    sim.game.active_player = target;
    let p = sim.game.players.get_mut(target).unwrap();
    p.civics.insert("exodus_imperative".into());
    p.free_configuration = true;
    configuration_fixture::select(&mut sim, target, &[key]);
    let reduced = 129;
    assert_eq!(recurring(&sim.rules, &sim.game, actor, target), reduced);
    assert_eq!(recurring(&sim.rules, &sim.game, target, actor), reverse);
    assert_eq!(recurring(&sim.rules, &sim.game, actor, third), to_third);
    assert_eq!(
        culture::tourism_to(&sim.rules, &sim.game, actor, target),
        reduced
    );

    let mut legacy_rules = (*sim.rules).clone();
    let legacy: PolicyEffect = serde_json::from_str(r#"{"Tourism":["Incoming",-20]}"#).unwrap();
    legacy_rules.policies.get_mut(key).unwrap().effects = vec![legacy];
    assert_eq!(recurring(&legacy_rules, &sim.game, actor, target), reduced);
    legacy_rules.policies.get_mut(key).unwrap().effects =
        vec![PolicyEffect::Tourism(TourismSource::Incoming, -100)];
    assert_eq!(recurring(&legacy_rules, &sim.game, actor, target), 0);
    let serialized = serde_json::to_string(&*sim.rules).unwrap();
    let round_trip: Ruleset = serde_json::from_str(&serialized).unwrap();
    assert_eq!(
        round_trip.policies[key].effects,
        sim.rules.policies[key].effects
    );

    let mut ineligible = sim.game.clone();
    ineligible
        .players
        .get_mut(target)
        .unwrap()
        .civics
        .remove("exodus_imperative");
    assert_eq!(recurring(&sim.rules, &ineligible, actor, target), 169);

    sim.game.active_player = actor;
    culture::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert_eq!(
        sim.game.systems.culture.tourism_by_target[&actor][&target],
        reduced
    );
    assert_eq!(
        sim.game.systems.culture.tourism_by_target[&actor][&third],
        to_third
    );
}

#[test]
fn tourism_cards_apply_to_great_work_sources_and_qualifying_trade_partners() {
    let (mut rules, mut game, home, away) = fixture();
    let [actor, target, third] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    configuration_fixture::neutral_government(&mut rules, &mut game, actor, [0, 3, 0, 0]);
    district(
        &mut game,
        home,
        DistrictKind::TheaterSquare,
        PlotId(101),
        &["amphitheater", "archaeological_museum", "broadcast_center"],
    );
    game.world.wonders.insert("hermitage".into(), home);
    let mut sim = c6_sim::Simulator {
        rules: std::sync::Arc::new(rules.clone()),
        game: game.clone(),
    };
    let p = sim.game.players.get_mut(actor).unwrap();
    p.civics
        .extend(["cultural_heritage", "space_race", "social_media"].map(str::to_owned));
    p.free_configuration = true;
    configuration_fixture::select(
        &mut sim,
        actor,
        &[
            "heritage_tourism",
            "satellite_broadcasts",
            "online_communities",
        ],
    );
    for (building, kind, added) in [
        ("hermitage", WorkKind::Art(ArtKind::Portrait), 200),
        ("archaeological_museum", WorkKind::Artifact, 300),
        ("broadcast_center", WorkKind::Music, 800),
        ("amphitheater", WorkKind::Writing, 0),
    ] {
        let works = vec![work(home, building, 0, kind, "test", actor)];
        game.systems.culture.works.clone_from(&works);
        sim.game.systems.culture.works = works;
        assert_eq!(
            culture::tourism_sources_in_city(&sim.rules, &sim.game, actor, home).secular,
            culture::tourism_sources_in_city(&rules, &game, actor, home).secular + added,
        );
    }
    let game = &mut sim.game;
    let base = i64::from(culture::tourism(&sim.rules, game, actor));
    assert!(base > 0);
    let no_route = culture::tourism_to(&sim.rules, game, actor, third);
    assert_eq!(culture::tourism_to(&sim.rules, game, actor, target), base);
    // One live connection is enough in either direction for the card and the base bonus.
    for (owner, origin, destination, percent) in
        [(target, away, home, 175), (actor, home, away, 175)]
    {
        let plot = game.cities.get(origin).unwrap().plot;
        let trader = game.units.insert(Unit {
            owner,
            kind: "trader".into(),
            hp: 100,
            plot,
            ..Default::default()
        });
        game.trade_routes.insert(c6_sim::trade::TradeRoute {
            owner,
            origin,
            destination,
            trader,
            path: vec![plot, game.cities.get(destination).unwrap().plot],
            path_domains: vec![],
            path_index: 0,
            returning: false,
            elapsed_turns: 0,
            started_turn: None,
        });
        assert_eq!(
            culture::tourism_to(&sim.rules, game, actor, target),
            base * percent / 100
        );
        assert_eq!(
            culture::tourism_to(&sim.rules, game, actor, third),
            no_route
        );
    }
    game.diplomacy.relation_mut(actor, target).at_war = true;
    assert_eq!(culture::tourism_to(&sim.rules, game, actor, target), base);
}

#[test]
fn tourism_policy_validation_requires_supported_scope_source_and_percentage() {
    let (mut rules, game, _, _) = fixture();
    let key = "future_counter_culture";
    let [PolicyEffect::TourismModifier(stock)] = rules.policies[key].effects.as_slice() else {
        panic!("expected the installed Space Tourism modifier");
    };
    let stock = *stock;
    for invalid in [
        TourismPolicyModifier {
            scope: TourismPolicyScope::SourceOutput,
            ..stock
        },
        TourismPolicyModifier {
            operation: Operation::Add(Value::Tourism {
                source: TourismSource::Incoming,
                percent: -20,
            }),
            ..stock
        },
        TourismPolicyModifier {
            operation: Operation::AddPercent(Value::Tourism {
                source: TourismSource::TradePartners,
                percent: -20,
            }),
            ..stock
        },
    ] {
        rules.policies.get_mut(key).unwrap().effects = vec![PolicyEffect::TourismModifier(invalid)];
        assert_eq!(
            c6_sim::validation::validate_game(&rules, &game),
            Err(format!("invalid policy effect: {key}")),
        );
    }
}

#[test]
fn per_opponent_floors_initial_count_and_death_are_canonical() {
    let (r, mut g, _, _) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let c = PlayerId(2);
    g.players.get_mut(c).unwrap().met.insert(b);
    culture::record_culture(&mut g, b, 100000);
    culture::accrue_tourism(&mut g, a, b, 59999);
    culture::accrue_tourism(&mut g, a, c, 59999);
    culture::accrue_tourism(&mut g, c, b, 59999);
    assert_eq!(culture::visiting_tourists(&g, a), 0);
    assert_eq!(culture::domestic_tourists(&g, b), 10);
    culture::accrue_tourism(&mut g, a, b, 1);
    assert_eq!(culture::visiting_tourists(&g, a), 1);
    assert_eq!(culture::domestic_tourists(&g, b), 9);
    culture::accrue_tourism(&mut g, c, b, 1);
    assert_eq!(culture::domestic_tourists(&g, b), 8);
    g.players.get_mut(c).unwrap().alive = false;
    assert_eq!(culture::visiting_tourists(&g, c), 0);
    assert_eq!(culture::domestic_tourists(&g, b), 8);
    culture::record_culture(&mut g, b, 1);
    assert_eq!(culture::domestic_tourists(&g, b), 9);
    g.players.get_mut(b).unwrap().alive = false;
    assert_eq!(culture::visiting_tourists(&g, a), 0);
    assert_eq!(culture::domestic_tourists(&g, b), 0);
    assert_eq!(culture::tourist_threshold(&g), 60000);
    assert_eq!(g.systems.culture.tourism_by_target[&a][&b], 60000);
    assert_eq!(g.systems.culture.tourism_by_target[&c][&b], 60000);
    assert_eq!(tourist_totals(&r, &g), [(a, 0, 0)]);
}

#[test]
fn online_tourist_totals_agree_across_race_dominance_and_victory() {
    let (r, mut g, _, _) = fixture();
    let [a, b, c] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    g.players.get_mut(c).unwrap().met.extend([a, b]);
    g.systems.environment.speed_percent = c6_sim::setup::GameSpeed::Online.percent();
    let threshold = culture::tourist_threshold(&g);
    assert_eq!(threshold, 60_000);
    culture::record_culture(&mut g, a, 10_000);
    culture::record_culture(&mut g, b, 50_000);
    culture::record_culture(&mut g, c, 10_000);
    culture::accrue_tourism(&mut g, a, b, 2 * threshold);
    culture::accrue_tourism(&mut g, c, b, threshold);
    culture::accrue_tourism(&mut g, a, c, threshold - 1);
    let won = |g: &Game| {
        c6_sim::systems::victories(&r, g)
            .iter()
            .any(|v| v.player == a && v.kind == VictoryKind::Culture)
    };
    assert_eq!(tourist_totals(&r, &g), [(a, 1, 2), (b, 2, 0), (c, 1, 1)]);
    assert!(!culture::culturally_dominates(&g, a, b));
    assert!(!culture::DominanceFacts::new(&g).dominates(a, b));
    assert!(!won(&g));

    culture::accrue_tourism(&mut g, a, c, 1);
    assert_eq!(culture::domestic_tourists(&g, c), 0);
    assert_eq!(tourist_totals(&r, &g), [(a, 1, 3), (b, 2, 0), (c, 0, 1)]);
    assert!(!culture::culturally_dominates(&g, a, b));
    assert!(won(&g));
    culture::on_player_turn(&r, &mut g, a);
    assert!(culture::DominanceFacts::new(&g).dominates(a, b));

    culture::accrue_tourism(&mut g, a, c, threshold);
    assert_eq!(culture::domestic_tourists(&g, c), 0);
    assert_eq!(culture::visiting_tourists(&g, a), 3);
    assert_eq!(tourist_totals(&r, &g), [(a, 1, 3), (b, 2, 0), (c, 0, 1)]);
}

#[test]
fn each_source_settles_only_its_own_truncated_tourist_share() {
    let (r, mut g, _, _) = fixture();
    let [a, b, c] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    g.players.get_mut(c).unwrap().met.insert(b);
    let d = g.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        ..Player::default()
    });
    g.players.get_mut(a).unwrap().met.insert(d);
    let threshold = culture::tourist_threshold(&g);
    // Both demands carry a partial tourist, which must not count in the cap.
    let pressure = 2 * threshold + threshold / 2;
    culture::accrue_tourism(&mut g, a, b, pressure);
    assert_eq!(culture::visiting_tourists(&g, a), 0);
    culture::record_culture(&mut g, b, 30000);
    culture::record_culture(&mut g, d, 10000);
    assert_eq!(culture::visiting_tourists(&g, a), 0); // Culture leaves A's settlement alone.
    assert_eq!(culture::domestic_tourists(&g, b), 1); // It counts A's current demand.
    culture::accrue_tourism(&mut g, a, b, 0);
    let ours = |g: &Game| rankings(&r, g, a).culture_rivals[&b].visiting_tourists_from;
    let theirs = |g: &Game| rankings(&r, g, c).culture_rivals[&b].visiting_tourists_from;
    assert_eq!((ours(&g), theirs(&g)), (2, 0));
    assert_eq!(g.systems.culture.remaining_domestic_tourists[&b], -1);
    culture::on_player_turn(&r, &mut g, a);
    assert!(culture::culturally_dominates(&g, a, d));

    culture::accrue_tourism(&mut g, c, b, pressure);
    assert_eq!((ours(&g), theirs(&g)), (2, 1)); // A still has its previous allocation.
    assert_eq!(culture::domestic_tourists(&g, b), 0);
    let snapshot = serde_json::to_string(&g).unwrap();
    let mut g: Game = serde_json::from_str(&snapshot).unwrap();
    assert_eq!((ours(&g), theirs(&g)), (2, 1));
    let mut legacy = g.clone();
    legacy.systems.culture.visiting_tourists_by_origin = None;
    legacy.systems.culture.remaining_domestic_tourists.clear();
    assert_eq!((ours(&legacy), theirs(&legacy)), (1, 1));

    culture::on_player_turn(&r, &mut g, a);
    assert_eq!((ours(&g), theirs(&g)), (1, 1));
    assert_eq!(g.systems.culture.remaining_domestic_tourists[&b], -1);
    culture::record_culture(&mut g, b, 1);
    assert_eq!(culture::domestic_tourists(&g, b), 1); // The remainder is domestic.
    assert!(culture::culturally_dominates(&g, a, d)); // Retained at equality.
    g.players.get_mut(a).unwrap().team = Some(1);
    g.players.get_mut(b).unwrap().team = Some(1);
    culture::settle_dominance(&mut g);
    assert_eq!(culture::visiting_tourists(&g, a), 1); // Settled stock visits survive a team change.
    assert_eq!(theirs(&g), 1); // Team changes do not settle unrelated pairs.
    assert!(!culture::culturally_dominates(&g, a, b));
    assert!(culture::culturally_dominates(&g, a, d)); // Retained at equality.

    let own = rankings(&r, &g, b);
    assert!(!own.culture_rivals.contains_key(&a));
    assert_eq!(own.culture_rivals[&c].visiting_tourists_from, 0);
    assert_eq!(culture::visiting_tourists(&g, c), 1);
}

#[test]
fn unsettled_rivals_can_temporarily_draw_the_same_underlying_capacity() {
    let (_, mut g, _, _) = fixture();
    let [a, b, c] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    g.players.get_mut(c).unwrap().met.insert(b);
    culture::record_culture(&mut g, b, 50000);
    let threshold = culture::tourist_threshold(&g);
    // Whole demands are 4 and 3, even though combined fractional pressure crosses 8.
    culture::accrue_tourism(&mut g, a, b, 4 * threshold + threshold * 3 / 4);
    culture::accrue_tourism(&mut g, c, b, 3 * threshold + threshold * 3 / 4);
    assert_eq!(culture::visiting_tourists(&g, a), 4);
    assert_eq!(culture::visiting_tourists(&g, c), 2);
    assert_eq!(culture::domestic_tourists(&g, b), 0);
    culture::accrue_tourism(&mut g, a, b, 0);
    assert_eq!(culture::visiting_tourists(&g, a), 2);
    assert_eq!(culture::visiting_tourists(&g, c), 2);
    assert_eq!(culture::domestic_tourists(&g, b), 1);
}

#[test]
fn aggregate_demand_uses_the_origins_contacts() {
    let (_, mut g, _, _) = fixture();
    let [a, b, c] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    g.players.get_mut(c).unwrap().met.remove(&b);
    assert!(g.players.get(b).unwrap().met.contains(&c));
    culture::record_culture(&mut g, b, 30000);
    let threshold = culture::tourist_threshold(&g);
    culture::accrue_tourism(&mut g, c, b, 2 * threshold);
    assert_eq!(culture::visiting_tourists(&g, c), 0);
    culture::accrue_tourism(&mut g, a, b, 2 * threshold);
    assert_eq!(culture::visiting_tourists(&g, a), 1);
    g.players.get_mut(c).unwrap().met.insert(b);
    g.players.get_mut(b).unwrap().team = Some(1);
    g.players.get_mut(c).unwrap().team = Some(1);
    culture::accrue_tourism(&mut g, c, b, 0);
    assert_eq!(culture::visiting_tourists(&g, c), 1);
    culture::accrue_tourism(&mut g, a, b, 0);
    assert_eq!(culture::visiting_tourists(&g, a), 1);
    g.players.get_mut(b).unwrap().met.remove(&c);
    culture::accrue_tourism(&mut g, a, b, 0);
    assert_eq!(culture::visiting_tourists(&g, a), 2);
}

#[test]
fn tourist_totals_clamp_after_deduction_and_ignore_ineligible_flows() {
    let (r, mut g, _, _) = fixture();
    let [a, b, c] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    g.players.get_mut(c).unwrap().met.insert(b);
    let threshold = culture::tourist_threshold(&g);
    let capacity = i64::from(u32::MAX) + 2;
    g.systems
        .culture
        .lifetime_culture
        .insert(b, (capacity * 10_000).into());
    g.systems
        .culture
        .remaining_domestic_tourists
        .insert(b, capacity);
    culture::accrue_tourism(&mut g, a, b, 4 * threshold);
    g.players.get_mut(c).unwrap().kind = PlayerKind::CityState;
    culture::accrue_tourism(&mut g, c, b, i64::MAX);
    culture::accrue_tourism(&mut g, b, b, i64::MAX);
    assert_eq!(culture::visiting_tourists(&g, b), 0);
    assert_eq!(culture::domestic_tourists(&g, b), u32::MAX - 2);
    assert_eq!(tourist_totals(&r, &g), [(a, 0, 4), (b, u32::MAX - 2, 0)]);

    culture::accrue_tourism(&mut g, a, b, i64::MAX);
    assert_eq!(culture::visiting_tourists(&g, a), u32::MAX);
    assert_eq!(culture::domestic_tourists(&g, b), 0);
    assert_eq!(tourist_totals(&r, &g), [(a, 0, u32::MAX), (b, 0, 0)]);
}
#[test]
fn wonder_tourism_uses_research_unlock_and_owner_eras() {
    let (r, mut g, city, _) = fixture();
    let actor = PlayerId(0);
    g.world.era = Era::Modern;
    for (kind, unlock, next) in [
        ("machu_picchu", Era::Classical, Era::Medieval),
        ("torre_de_belem", Era::Renaissance, Era::Industrial),
    ] {
        g.world.wonders.insert(kind.into(), city);
        g.players.get_mut(actor).unwrap().era = unlock;
        assert_eq!(
            culture::tourism_sources(&r, &g, actor).secular,
            200,
            "{kind}"
        );

        g.players.get_mut(actor).unwrap().era = next;
        assert_eq!(
            culture::tourism_sources_in_city(&r, &g, actor, city).secular,
            300,
            "{kind}"
        );
        g.world.wonders.remove(kind);
    }
}

#[test]
fn wonder_tourism_and_production_use_the_later_research_prerequisite() {
    use c6_sim::environment::{self, Age, Dedication};

    let (mut r, mut g, city, _) = fixture();
    let actor = PlayerId(0);
    let mut wonder = r.wonders["pyramids"].clone();
    wonder.requirements.technology = Some("engineering".into());
    wonder.requirements.civic = Some("civil_engineering".into());
    r.wonders.insert("test_wonder".into(), wonder);

    let player = g.players.get_mut(actor).unwrap();
    player.era = Era::Modern;
    player.civics.insert("state_workforce".into());
    player.policies.insert("corvee".into());
    let age = g.systems.environment.eras.entry(actor).or_default();
    age.age = Age::Golden;
    age.dedications.insert(Dedication::HeartbeatOfSteam);

    g.world.wonders.insert("test_wonder".into(), city);
    assert_eq!(culture::tourism_sources(&r, &g, actor).secular, 300);
    g.world.wonders.remove("test_wonder");

    let wonder_order = Production::Wonder {
        kind: "test_wonder".into(),
        plot: g.cities.get(city).unwrap().plot,
        layout: WonderLayout::SinglePlot,
    };
    assert_eq!(
        environment::production_percent(&r, &g, actor, &wonder_order),
        10
    );
    assert_eq!(
        c6_sim::ordinary_content::production_percent(&r, &g, city, &wonder_order),
        0
    );
}

#[test]
fn improvement_tourism_follows_the_affiliated_city_radius() {
    let (mut r, mut g, city, foreign) = fixture();
    let actor = PlayerId(0);
    let center = g.cities.get(city).unwrap().plot;
    g.board = Board::new(20, 14, true, Plot::default());
    g.systems.geography.wonders.clear();
    let hex = g.board.hex(center).unwrap();
    let site = |offset| {
        g.board
            .id_at(Hex {
                q: hex.q - offset,
                r: hex.r,
            })
            .unwrap()
    };
    let [third, fourth, other_center] = [3, 4, 6].map(site);
    assert_eq!(g.board.distance(center, third), Some(3));
    assert_eq!(g.board.distance(center, fourth), Some(4));
    assert_eq!(g.board.distance(other_center, fourth), Some(2));
    let other = g.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: other_center,
        population: 1,
        territory: [other_center, third].into(),
        ..City::default()
    });
    for id in [city, other, foreign] {
        let city = g.cities.get(id).unwrap();
        let tile = g.board.get_mut(city.plot).unwrap();
        tile.owner = Some(city.owner);
        tile.city = Some(id);
    }
    let player = g.players.get_mut(actor).unwrap();
    player.civilization = "sweden".into();
    player.leader = "kristina".into();
    player.cities.push(other);
    player.technologies.insert("flight".into());
    g.cities
        .get_mut(city)
        .unwrap()
        .territory
        .extend([third, fourth]);
    for (plot, direction) in [(third, 1), (fourth, 4)] {
        let tile = g.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.appeal = 4;
        let neighbor = g.board.neighbors(plot)[direction];
        g.board.get_mut(neighbor).unwrap().feature = Some(Feature::Woods);
    }

    let def = r.improvements.get_mut("mine").unwrap();
    def.tourism = 100;
    def.yields.culture = 300;
    def.flight_tourism_source = Some(c6_sim::rules::FlightTourismSource::Culture);
    def.adjacency_effects
        .push(c6_sim::rules::ImprovementAdjacencyEffect {
            source: c6_sim::rules::ImprovementAdjacencySource::Feature(Feature::Woods),
            yields: Default::default(),
            tourism: 200,
        });
    let tourism = |game: &Game| {
        [
            culture::tourism_sources(&r, game, actor).secular,
            culture::tourism_sources_in_city(&r, game, actor, city).secular,
            culture::tourism_sources_in_city(&r, game, actor, other).secular,
        ]
    };

    for (kind, inner, outer) in [
        (
            "seaside_resort",
            i64::from(c6_sim::geography::appeal_value(&g, third)) * 100,
            i64::from(c6_sim::geography::appeal_value(&g, fourth)) * 100,
        ),
        ("mine", 600, 600),
        ("open_air_museum", 200, 200),
    ] {
        for plot in [third, fourth] {
            g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                kind: kind.into(),
                pillaged: false,
            });
        }
        assert_eq!(tourism(&g), [inner, inner, 0], "{kind}");
        g.cities.get_mut(city).unwrap().territory.remove(&fourth);
        g.cities.get_mut(other).unwrap().territory.insert(fourth);
        assert_eq!(tourism(&g), [inner + outer, inner, outer], "{kind}");
        g.cities.get_mut(other).unwrap().territory.remove(&fourth);
        g.cities.get_mut(city).unwrap().territory.insert(fourth);
    }
}

fn golden_gate_tourism_fixture() -> (Ruleset, Game, PlayerId, [CityId; 2]) {
    let (rules, mut game, host, other) = fixture();
    let actor = PlayerId(0);
    transfer_city(&rules, &mut game, other, actor).unwrap();
    game.board = Board::new(20, 14, true, Plot::default());
    game.systems.geography.wonders.clear();
    for id in [host, other] {
        let city = game.cities.get(id).unwrap();
        let tile = game.board.get_mut(city.plot).unwrap();
        tile.owner = Some(actor);
        tile.city = Some(id);
    }
    game.world.wonders.insert("golden_gate_bridge".into(), host);
    (rules, game, actor, [host, other])
}

fn secular_tourism(rules: &Ruleset, game: &Game, actor: PlayerId, cities: [CityId; 2]) -> [i64; 3] {
    [
        culture::tourism_sources(rules, game, actor).secular,
        culture::tourism_sources_in_city(rules, game, actor, cities[0]).secular,
        culture::tourism_sources_in_city(rules, game, actor, cities[1]).secular,
    ]
}

#[test]
fn golden_gate_improvement_tourism_applies_after_cristo_and_flight() {
    let (mut rules, mut game, actor, cities @ [host, other]) = golden_gate_tourism_fixture();
    game.world.wonders.insert("cristo_redentor".into(), other);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("flight".into());
    let base = 100;
    let flight = 300;
    let resort = rules.improvements.get_mut("seaside_resort").unwrap();
    resort.tourism = base;
    resort.yields.culture = flight;
    resort.flight_tourism_source = Some(FlightTourismSource::Culture);
    let plots = cities.map(|id| {
        let city = game.cities.get_mut(id).unwrap();
        let plot = game.board.neighbors(city.plot)[0];
        city.territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.appeal = 3;
        plot
    });
    let appeal = plots.map(|plot| i64::from(c6_sim::geography::appeal_value(&game, plot)));
    let mut improved = game.clone();
    for plot in plots {
        improved.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: "seaside_resort".into(),
            pillaged: false,
        });
    }
    let check = |rules: &Ruleset, game: &Game, improved: &Game, local_percent, resort_percent| {
        let before = secular_tourism(rules, game, actor, cities);
        let after = secular_tourism(rules, improved, actor, cities);
        let [inner, outer] =
            appeal.map(|appeal| appeal * resort_percent + i64::from(base + flight));
        let local = inner * local_percent / 100;
        assert_eq!(
            after,
            [
                before[0] + local + outer,
                before[1] + local,
                before[2] + outer
            ]
        );
    };
    check(&rules, &game, &improved, 200, 200);

    let custom_key = "custom_city_improvement_tourism";
    let mut custom = rules.wonders["pyramids"].clone();
    custom.effects = vec![WonderEffect::Tourism(TourismSource::Improvements, 25)];
    rules.wonders.insert(custom_key.into(), custom);
    for game in [&mut game, &mut improved] {
        game.world.wonders.insert(custom_key.into(), host);
    }
    check(&rules, &game, &improved, 225, 200);

    let bridge = rules.wonders.get_mut("golden_gate_bridge").unwrap();
    let improvement_operation = Operation::AddPercent(Value::Tourism {
        source: TourismSource::Improvements,
        percent: 100,
    });
    for rule in &mut bridge.modifier_rules {
        rule.operations
            .retain(|operation| *operation != improvement_operation);
    }
    check(&rules, &game, &improved, 125, 200);
    rules.wonders.remove(custom_key);
    check(&rules, &game, &improved, 100, 200);

    let player_rule = rules
        .wonders
        .get_mut("cristo_redentor")
        .unwrap()
        .modifier_rules
        .iter_mut()
        .find(|rule| rule.recipient == RecipientKind::Player)
        .unwrap();
    player_rule.operations[0] = Operation::AddPercent(Value::Tourism {
        source: TourismSource::SeasideResorts,
        percent: 50,
    });
    check(&rules, &game, &improved, 100, 150);

    let cristo = rules.wonders.get_mut("cristo_redentor").unwrap();
    cristo
        .modifier_rules
        .retain(|rule| rule.recipient != RecipientKind::Player);
    check(&rules, &game, &improved, 100, 100);
    rules
        .wonders
        .get_mut("cristo_redentor")
        .unwrap()
        .effects
        .push(WonderEffect::SeasideResortTourism(40));
    check(&rules, &game, &improved, 100, 140);
}

#[test]
fn golden_gate_national_park_tourism_uses_installed_city_effects_with_dedication() {
    use c6_sim::environment::{Age, Dedication};

    let (mut rules, mut game, actor, cities @ [_, other]) = golden_gate_tourism_fixture();
    let parks = cities.map(|id| {
        let city = game.cities.get_mut(id).unwrap();
        let center = game.board.hex(city.plot).unwrap();
        let plots = [(1, -1), (2, -1), (2, -2), (1, 0)].map(|(q, r)| {
            let plot = game
                .board
                .id_at(Hex {
                    q: center.q + q,
                    r: center.r + r,
                })
                .unwrap();
            city.territory.insert(plot);
            let tile = game.board.get_mut(plot).unwrap();
            tile.owner = Some(actor);
            tile.appeal = 3;
            plot
        });
        culture::Park { city: id, plots }
    });
    let mut with_parks = game.clone();
    with_parks.systems.culture.parks.extend(parks.clone());
    let [inner, outer] = parks.each_ref().map(|park| {
        park.plots
            .iter()
            .map(|&plot| i64::from(c6_sim::geography::appeal_value(&with_parks, plot)) * 100)
            .sum::<i64>()
    });
    let check = |rules: &Ruleset, game: &Game, with_parks: &Game, local, neighbor| {
        let before = secular_tourism(rules, game, actor, cities);
        let after = secular_tourism(rules, with_parks, actor, cities);
        assert_eq!(
            after,
            [
                before[0] + local + neighbor,
                before[1] + local,
                before[2] + neighbor
            ]
        );
    };
    check(&rules, &game, &with_parks, inner * 2, outer);

    for game in [&mut game, &mut with_parks] {
        let era = game.systems.environment.eras.entry(actor).or_default();
        era.age = Age::Golden;
        era.dedications.insert(Dedication::WishYouWereHere);
    }
    check(&rules, &game, &with_parks, inner * 4, outer * 2);

    let bridge = rules.wonders.get_mut("golden_gate_bridge").unwrap();
    let park_operation = Operation::AddPercent(Value::Tourism {
        source: TourismSource::NationalParks,
        percent: 100,
    });
    for rule in &mut bridge.modifier_rules {
        rule.operations
            .retain(|operation| *operation != park_operation);
    }
    check(&rules, &game, &with_parks, inner * 2, outer * 2);

    let custom_key = "custom_national_park_tourism";
    let mut custom = rules.wonders["pyramids"].clone();
    custom.effects = vec![WonderEffect::Tourism(TourismSource::NationalParks, 100)];
    rules.wonders.insert(custom_key.into(), custom);
    for game in [&mut game, &mut with_parks] {
        game.world.wonders.insert(custom_key.into(), other);
    }
    check(&rules, &game, &with_parks, inner * 2, outer * 4);
}

#[test]
fn national_park_tourism_uses_signed_appeal_and_retains_submerged_members() {
    let (rules, mut game, actor, [host, other]) = golden_gate_tourism_fixture();
    let target = PlayerId(2);
    game.world.wonders.remove("golden_gate_bridge");
    game.world.wonders.insert("pyramids".into(), other);
    let center = game.board.hex(game.cities.get(host).unwrap().plot).unwrap();
    let plots = [(1, -1), (2, -1), (2, -2), (1, 0)].map(|(q, r)| {
        let plot = game
            .board
            .id_at(Hex {
                q: center.q + q,
                r: center.r + r,
            })
            .unwrap();
        game.cities.get_mut(host).unwrap().territory.insert(plot);
        game.board.get_mut(plot).unwrap().owner = Some(actor);
        plot
    });
    game.systems
        .culture
        .parks
        .push(culture::Park { city: host, plots });
    game.board.get_mut(plots[3]).unwrap().terrain = Terrain::Coast;
    for (plot, wanted) in plots.into_iter().zip([2, 2, -10, 30]) {
        let appeal = c6_sim::geography::appeal_value(&game, plot);
        game.board.get_mut(plot).unwrap().appeal += wanted - appeal;
    }
    let era = game.systems.environment.eras.entry(actor).or_default();
    era.age = c6_sim::environment::Age::Golden;
    era.dedications
        .insert(c6_sim::environment::Dedication::WishYouWereHere);
    assert!(culture::protected_plot(&game, plots[3]));
    assert_eq!(
        culture::tourism_sources_in_city(&rules, &game, actor, host).secular,
        -600
    );
    assert_eq!(culture::tourism_to(&rules, &game, actor, target), 200);

    assert!(culture::create_relic(&mut game, actor, Some(host)));
    assert_eq!(culture::tourism_to(&rules, &game, actor, target), 400);
    game.players
        .get_mut(target)
        .unwrap()
        .civics
        .insert("enlightenment".into());
    assert_eq!(culture::tourism_to(&rules, &game, actor, target), 200);
}

#[test]
fn wonder_tourism_percent_is_scoped_to_current_city_and_owner() {
    let (rules, mut game, actor, [host, other]) = golden_gate_tourism_fixture();
    let captor = PlayerId(1);
    game.world.wonders.insert("cristo_redentor".into(), other);
    let local_sources = [TourismSource::NationalParks, TourismSource::Improvements];
    for source in local_sources {
        assert_eq!(tourism_percent(&rules, &game, actor, host, source), 100);
        assert_eq!(tourism_percent(&rules, &game, actor, other, source), 0);
    }
    let resort = TourismSource::SeasideResorts;
    assert_eq!(tourism_percent(&rules, &game, actor, host, resort), 100);
    assert_eq!(tourism_percent(&rules, &game, actor, other, resort), 100);
    assert_eq!(tourism_percent(&rules, &game, captor, other, resort), 0);

    transfer_city(&rules, &mut game, other, captor).unwrap();
    assert_eq!(tourism_percent(&rules, &game, actor, host, resort), 0);
    assert_eq!(tourism_percent(&rules, &game, captor, other, resort), 100);

    transfer_city(&rules, &mut game, host, captor).unwrap();
    for source in local_sources {
        assert_eq!(tourism_percent(&rules, &game, actor, host, source), 0);
        assert_eq!(tourism_percent(&rules, &game, captor, host, source), 100);
        assert_eq!(tourism_percent(&rules, &game, captor, other, source), 0);
    }
    assert_eq!(tourism_percent(&rules, &game, captor, host, resort), 100);
}

#[test]
fn st_basils_cathedral_adds_base_relic_tourism_to_reliquaries() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target, WorkType};

    let (rules, mut game, host, neighbor) = fixture();
    let actor = PlayerId(0);
    transfer_city(&rules, &mut game, neighbor, actor).unwrap();
    for (city, plot) in [(host, PlotId(102)), (neighbor, PlotId(112))] {
        district(&mut game, city, DistrictKind::HolySite, plot, &["temple"]);
        game.systems
            .culture
            .works
            .push(work(city, "temple", 0, WorkKind::Relic, "relic", actor));
    }
    let check = |game: &Game, expected: [i64; 2]| {
        assert_eq!(
            [host, neighbor]
                .map(|city| culture::tourism_sources_in_city(&rules, game, actor, city).religious),
            expected
        );
        assert_eq!(
            culture::tourism_sources(&rules, game, actor).religious,
            expected.iter().sum::<i64>()
        );
    };
    let wonder = "st_basils_cathedral";
    check(&game, [800, 800]);
    game.world.wonders.insert(wonder.into(), host);
    check(&game, [1600, 800]);
    assert_eq!(culture::city_yields(&rules, &game, host).faith, 400);
    assert_eq!(
        culture::slots(&game, host)
            .iter()
            .filter(|slot| slot.building == wonder)
            .count(),
        3
    );

    let religion = game.world.religions.insert(Religion {
        founder: actor,
        holy_city: None,
        name: "Reliquaries".into(),
        beliefs: ["reliquaries".into()].into(),
    });
    for city in [host, neighbor] {
        c6_sim::religion::force_majority(&mut game, city, religion);
    }
    game.world.wonders.remove(wonder);
    check(&game, [2400, 2400]);
    assert_eq!(culture::city_yields(&rules, &game, host).faith, 1200);
    game.world.wonders.insert(wonder.into(), host);
    check(&game, [3200, 2400]);
    assert_eq!(culture::city_yields(&rules, &game, host).faith, 1200);

    game.systems.congress.active.push(Enactment {
        resolution: Resolution::HeritageOrganization,
        side: Side::A,
        target: Target::Work(WorkType::Relic),
        expires: game.turn + 1,
    });
    check(&game, [4000, 3200]);
    assert_eq!(culture::city_yields(&rules, &game, host).faith, 1200);

    game.world.religions.get_mut(religion).unwrap().holy_city = Some(host);
    game.systems.congress.active.push(Enactment {
        resolution: Resolution::HeritageOrganization,
        side: Side::B,
        target: Target::Work(WorkType::Writing),
        expires: game.turn + 1,
    });
    check(&game, [5600, 3200]);
    game.systems.congress.active[1].target = Target::Work(WorkType::Relic);
    check(&game, [1600, 0]);
    assert_eq!(culture::city_yields(&rules, &game, host).faith, 1200);

    game.turn += 1;
    check(&game, [4800, 2400]);
}

#[test]
fn heritage_organization_adds_unthemed_base_to_themed_relics() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target, WorkType};

    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    game.players.get_mut(actor).unwrap().leader = "kristina".into();
    let wonder = "st_basils_cathedral";
    game.world.wonders.insert(wonder.into(), city);
    for index in 0..3 {
        game.systems
            .culture
            .works
            .push(work(city, wonder, index, WorkKind::Relic, "relic", actor));
    }
    assert!(culture::themed(&game, city, wonder));
    let before = culture::tourism_sources(&rules, &game, actor).religious;
    game.systems.congress.active.push(Enactment {
        resolution: Resolution::HeritageOrganization,
        side: Side::A,
        target: Target::Work(WorkType::Relic),
        expires: game.turn + 1,
    });
    assert_eq!(
        culture::tourism_sources(&rules, &game, actor).religious,
        before + 3 * 800
    );
}

#[test]
fn st_basils_cathedral_religious_tourism_follows_live_wonder_rules_and_ownership() {
    let (mut rules, mut game, host, neighbor) = fixture();
    let [actor, captor] = [PlayerId(0), PlayerId(1)];
    transfer_city(&rules, &mut game, neighbor, actor).unwrap();
    for (city, founder) in [(host, actor), (neighbor, captor)] {
        game.world.religions.insert(Religion {
            founder,
            holy_city: Some(city),
            name: format!("Religion of {founder:?}"),
            beliefs: Default::default(),
        });
    }
    let local = |rules: &Ruleset, game: &Game, actor, city| {
        culture::tourism_sources_in_city(rules, game, actor, city).religious
    };
    let wonder = "st_basils_cathedral";
    assert_eq!(local(&rules, &game, actor, host), 800);
    game.world.wonders.insert(wonder.into(), host);
    assert_eq!(local(&rules, &game, actor, host), 1600);
    assert_eq!(local(&rules, &game, actor, neighbor), 800);
    assert_eq!(
        tourism_percent(&rules, &game, actor, host, TourismSource::Relics),
        100
    );

    let definition = rules.wonders.get_mut(wonder).unwrap();
    let religious = |percent| {
        Operation::AddPercent(Value::Tourism {
            source: TourismSource::Religious,
            percent,
        })
    };
    let rule_index = definition
        .modifier_rules
        .iter()
        .position(|rule| rule.operations.contains(&religious(100)))
        .unwrap();
    definition.modifier_rules[rule_index].operations = vec![religious(50)];
    assert_eq!(local(&rules, &game, actor, host), 1200);
    rules
        .wonders
        .get_mut(wonder)
        .unwrap()
        .modifier_rules
        .remove(rule_index);
    assert_eq!(local(&rules, &game, actor, host), 800);

    let definition = rules.wonders.get_mut(wonder).unwrap();
    definition.effects.extend([
        WonderEffect::ReligiousTourism(25),
        WonderEffect::Tourism(TourismSource::Relics, 50),
    ]);
    assert_eq!(local(&rules, &game, actor, host), 1000);
    assert_eq!(
        tourism_percent(&rules, &game, actor, host, TourismSource::Religious),
        25
    );
    assert_eq!(
        tourism_percent(&rules, &game, actor, host, TourismSource::Relics),
        75
    );
    game.systems
        .culture
        .works
        .push(work(host, wonder, 0, WorkKind::Relic, "relic", actor));
    assert_eq!(local(&rules, &game, actor, host), 2400);

    transfer_city(&rules, &mut game, host, captor).unwrap();
    assert_eq!(local(&rules, &game, actor, host), 0);
    assert_eq!(local(&rules, &game, actor, neighbor), 800);
    assert_eq!(local(&rules, &game, captor, host), 2400);
}

#[test]
fn wonder_tourism_rules_require_supported_sources_operations_and_recipients() {
    let mut rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let value = Value::Tourism {
        source: TourismSource::NationalParks,
        percent: 100,
    };
    let city = Rule {
        recipient: RecipientKind::City,
        conditions: vec![RecipientCondition::SameCity],
        operations: vec![Operation::AddPercent(value)],
    };
    for invalid in [
        Rule {
            recipient: RecipientKind::Plot,
            ..city.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::SameCity, RecipientCondition::SameOwner],
            ..city.clone()
        },
        Rule {
            operations: vec![Operation::Add(value)],
            ..city.clone()
        },
        Rule {
            operations: vec![Operation::AddPercent(Value::Tourism {
                source: TourismSource::Relics,
                percent: 100,
            })],
            ..city.clone()
        },
        Rule {
            operations: vec![Operation::AddPercent(Value::Tourism {
                source: TourismSource::SeasideResorts,
                percent: 100,
            })],
            ..city.clone()
        },
        Rule {
            recipient: RecipientKind::Player,
            conditions: vec![RecipientCondition::SameOwner],
            operations: vec![Operation::AddPercent(Value::Tourism {
                source: TourismSource::Religious,
                percent: 100,
            })],
        },
    ] {
        rules
            .wonders
            .get_mut("golden_gate_bridge")
            .unwrap()
            .modifier_rules = vec![invalid];
        let error = c6_sim::validation::validate_game(&rules, &game).unwrap_err();
        assert!(error.contains("wonder Tourism modifier"), "{error}");
    }
}

#[test]
fn art_theming_categories_creators_and_cooldown() {
    let (r, mut g, c, _) = fixture();
    let p = PlotId(102);
    district(&mut g, c, DistrictKind::TheaterSquare, p, &["art_museum"]);
    for (i, creator) in ["a", "b", "c"].iter().enumerate() {
        g.systems.culture.works.push(work(
            c,
            "art_museum",
            i as u8,
            WorkKind::Art(ArtKind::Landscape),
            creator,
            PlayerId(0),
        ));
    }
    assert!(culture::themed(&g, c, "art_museum"));
    assert_eq!(culture::city_yields(&r, &g, c).culture, 1800);
    assert_eq!(culture::tourism(&r, &g, PlayerId(0)), 1200);
    g.systems.culture.work_created_turn.insert(0, g.turn);
    assert!(!culture::work_move_allowed(&g, 0));
    g.turn += 10;
    assert!(culture::work_move_allowed(&g, 0));
    g.systems.culture.works[1].creator = "a".into();
    assert!(!culture::themed(&g, c, "art_museum"));
}
#[test]
fn art_museum_yields_use_physical_slot_order_and_live_theming() {
    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    let museum = "art_museum";
    let plot = PlotId(102);
    let artist = "kamal_ud_din_behzad";
    let kind = WorkKind::Art(ArtKind::Landscape);
    district(
        &mut game,
        city,
        DistrictKind::TheaterSquare,
        plot,
        &[museum],
    );
    for (slot, creator) in [(2, artist), (0, artist), (1, "other_artist")] {
        game.systems
            .culture
            .works
            .push(work(city, museum, slot, kind, creator, actor));
    }
    let yields = |game: &Game| {
        (
            culture::city_yields(&rules, game, city).culture,
            culture::tourism_sources_in_city(&rules, game, actor, city).secular,
            culture::tourism_sources(&rules, game, actor).secular,
        )
    };
    assert!(!culture::themed(&game, city, museum));
    assert_eq!(yields(&game), (700, 700, 700));

    let leader = &mut game.players.get_mut(actor).unwrap().leader;
    let original_leader = std::mem::replace(leader, "kristina".into());
    assert!(culture::themed(&game, city, museum));
    assert_eq!(yields(&game), (1400, 1400, 1400));
    game.players.get_mut(actor).unwrap().leader = original_leader;

    // A destroyed record leaves the theming count and still occupies an earlier
    // slot for the repeat-artist check. Replacing it restores natural theming.
    game.systems.culture.destroyed_works.insert(1);
    assert!(!culture::themed(&game, city, museum));
    assert_eq!(yields(&game), (400, 300, 300));
    game.systems
        .culture
        .works
        .push(work(city, museum, 0, kind, "replacement_artist", actor));
    assert!(culture::themed(&game, city, museum));
    assert_eq!(yields(&game), (1400, 1000, 1000));

    let district = game.board.get(plot).unwrap().district.unwrap();
    let intact_culture = c6_sim::query::city_yields(&rules, &game, city).culture;
    let intact_points = culture::city_great_people_points(&rules, &game, city);
    for (district_pillaged, museum_pillaged) in [(false, true), (true, false), (true, true)] {
        let theater = game.districts.get_mut(district).unwrap();
        theater.pillaged = district_pillaged;
        theater.buildings.set_pillaged(museum, museum_pillaged);
        assert!(culture::themed(&game, city, museum));
        assert_eq!(yields(&game), (1400, 1000, 1000));
        assert!(c6_sim::query::city_yields(&rules, &game, city).culture < intact_culture);
        assert!(
            culture::city_great_people_points(&rules, &game, city)[&culture::Class::Artist]
                < intact_points[&culture::Class::Artist]
        );
    }
}
#[test]
fn artifacts_must_fill_museum_and_distinct_origins_theme() {
    let (_, mut g, c, _) = fixture();
    district(
        &mut g,
        c,
        DistrictKind::TheaterSquare,
        PlotId(102),
        &["archaeological_museum"],
    );
    let district = g.board.get(PlotId(102)).unwrap().district.unwrap();
    let theater = g.districts.get_mut(district).unwrap();
    theater.pillaged = true;
    theater
        .buildings
        .set_pillaged("archaeological_museum", true);
    for i in 0..2 {
        g.systems.culture.works.push(work(
            c,
            "archaeological_museum",
            i,
            WorkKind::Artifact,
            "site",
            PlayerId(u32::from(i)),
        ));
    }
    assert!(!culture::work_move_allowed(&g, 0));
    g.systems.culture.works.push(work(
        c,
        "archaeological_museum",
        2,
        WorkKind::Artifact,
        "site",
        PlayerId(2),
    ));
    assert!(culture::work_move_allowed(&g, 0));
    assert!(culture::themed(&g, c, "archaeological_museum"));
    g.systems.culture.works[2].origin = PlayerId(1);
    assert!(!culture::themed(&g, c, "archaeological_museum"));
}
#[test]
fn researched_enlightenment_halves_religious_tourism_until_cristo_redentor() {
    let (r, mut g, c, foreign) = fixture();
    let [actor, target, third] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    // Early Empire enforces borders. Keep the destination closed so this test
    // isolates religious penalties without an additional Open Borders modifier.
    g.players
        .get_mut(target)
        .unwrap()
        .civics
        .insert("early_empire".into());
    assert!(!c6_sim::diplomacy::has_open_borders(&r, &g, target, actor));
    let rel = g.world.religions.insert(Religion {
        founder: actor,
        holy_city: Some(c),
        name: "Reliquaries".into(),
        beliefs: ["reliquaries".into()].into(),
    });
    let other = g.world.religions.insert(Religion {
        founder: target,
        holy_city: Some(foreign),
        name: "Other".into(),
        beliefs: Default::default(),
    });
    g.players.get_mut(actor).unwrap().religion = Some(rel);
    g.players.get_mut(target).unwrap().religion = Some(other);
    g.cities
        .get_mut(c)
        .unwrap()
        .religion_followers
        .insert(rel, 5);
    let set_target_religion = |g: &mut Game, religion| {
        g.cities.get_mut(foreign).unwrap().religion_followers = [(religion, 5)].into();
    };
    set_target_religion(&mut g, other);

    assert!(culture::create_relic(&mut g, actor, Some(c)));
    assert!(!culture::create_relic(&mut g, actor, Some(c)));
    assert_eq!(culture::city_yields(&r, &g, c).faith, 1200);
    district(
        &mut g,
        c,
        DistrictKind::TheaterSquare,
        PlotId(102),
        &["art_museum"],
    );
    g.systems.culture.works.push(work(
        c,
        "art_museum",
        0,
        WorkKind::Art(ArtKind::Religious),
        "artist",
        actor,
    ));
    let sources = culture::tourism_sources(&r, &g, actor);
    assert_eq!((sources.secular, sources.religious), (200, 3200));
    set_target_religion(&mut g, rel);
    assert_eq!(culture::tourism_to(&r, &g, actor, target), 3400);
    set_target_religion(&mut g, other);
    assert_eq!(culture::tourism_to(&r, &g, actor, target), 1800);

    g.cities
        .get_mut(foreign)
        .unwrap()
        .religion_followers
        .clear();
    assert_eq!(culture::tourism_to(&r, &g, actor, target), 3400);
    set_target_religion(&mut g, ReligionId(u32::MAX));
    assert_eq!(culture::tourism_to(&r, &g, actor, target), 3400);
    set_target_religion(&mut g, other);
    g.players.get_mut(actor).unwrap().religion = Some(ReligionId(u32::MAX));
    assert_eq!(culture::tourism_to(&r, &g, actor, target), 3400);
    g.players.get_mut(actor).unwrap().religion = Some(rel);

    let enlightenment = "enlightenment";
    let prerequisites = r.civics[enlightenment].prerequisites.clone();
    g.players
        .get_mut(target)
        .unwrap()
        .civics
        .extend(prerequisites);
    let cost = research::full_cost(&r, &g, Civic, enlightenment).unwrap();
    research::select(&r, &mut g, target, Civic, enlightenment.into()).unwrap();
    research::credit_income(&r, &mut g, target, Civic, cost).unwrap();
    assert!(Civic.completed(g.players.get(target).unwrap(), enlightenment));
    assert_eq!(culture::tourism_to(&r, &g, actor, target), 1000);

    set_target_religion(&mut g, rel);
    assert_eq!(culture::tourism_to(&r, &g, actor, target), 1800);

    let plot = PlotId(120);
    let cristo_city = g.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        population: 1,
        territory: [plot].into(),
        ..City::default()
    });
    g.players.get_mut(actor).unwrap().cities.push(cristo_city);
    let tile = g.board.get_mut(plot).unwrap();
    tile.owner = Some(actor);
    tile.city = Some(cristo_city);
    let cristo = "cristo_redentor";
    g.world.wonders.insert(cristo.into(), cristo_city);
    let secular_with_cristo = culture::tourism_sources(&r, &g, actor).secular;
    assert_eq!(
        culture::tourism_to(&r, &g, actor, target),
        secular_with_cristo + 3200
    );
    set_target_religion(&mut g, other);
    assert_eq!(
        culture::tourism_to(&r, &g, actor, target),
        secular_with_cristo + 1600
    );

    let mut custom_wonder_rules = r.clone();
    let definition = custom_wonder_rules.wonders[cristo].clone();
    custom_wonder_rules
        .wonders
        .get_mut(cristo)
        .unwrap()
        .effects
        .retain(|effect| *effect != WonderEffect::NoReligiousTourismPenalty);
    assert_eq!(
        culture::tourism_to(&custom_wonder_rules, &g, actor, target),
        secular_with_cristo + 800
    );

    let custom_wonder = "custom_religious_tourism_wonder";
    custom_wonder_rules
        .wonders
        .insert(custom_wonder.into(), definition);
    let mut custom_game = g.clone();
    custom_game.world.wonders.remove(cristo);
    custom_game
        .world
        .wonders
        .insert(custom_wonder.into(), cristo_city);
    assert_eq!(
        culture::tourism_to(&custom_wonder_rules, &custom_game, actor, target),
        secular_with_cristo + 1600
    );

    transfer_city(&r, &mut g, cristo_city, third).unwrap();
    assert_eq!(g.world.wonders[cristo], cristo_city);
    assert_eq!(culture::tourism_to(&r, &g, actor, target), 1000);

    let mut custom_rules = r.clone();
    let legacy_key = "the_enlightenment";
    custom_rules
        .civics
        .insert(legacy_key.into(), r.civics[enlightenment].clone());
    assert!(grant_research(&custom_rules, &mut g, target, legacy_key, true).unwrap());
    assert_eq!(culture::tourism_to(&custom_rules, &g, actor, target), 1000);
    g.players
        .get_mut(target)
        .unwrap()
        .civics
        .remove(enlightenment);
    assert_eq!(culture::tourism_to(&custom_rules, &g, actor, target), 1000);
}
#[test]
fn religious_tourism_halves_each_city_subtotal_before_combining_them() {
    let (mut r, mut g, home, foreign) = fixture();
    let [actor, target] = [PlayerId(0), PlayerId(1)];
    let second = g.cities.insert(City {
        owner: actor,
        ..City::default()
    });
    let home_faith = g.world.religions.insert(Religion {
        founder: actor,
        holy_city: Some(home),
        ..Religion::default()
    });
    let other_faith = g.world.religions.insert(Religion {
        founder: target,
        holy_city: Some(second),
        ..Religion::default()
    });
    let home_player = g.players.get_mut(actor).unwrap();
    home_player.cities.push(second);
    home_player.religion = Some(home_faith);
    home_player.technologies.insert("computers".into());
    let foreign_player = g.players.get_mut(target).unwrap();
    foreign_player
        .civics
        .extend(["early_empire".into(), "enlightenment".into()]);
    g.cities
        .get_mut(foreign)
        .unwrap()
        .religion_followers
        .insert(other_faith, 5);
    let mut wonder = r.wonders["st_basils_cathedral"].clone();
    let modifier = Operation::AddPercent(Value::Tourism {
        source: TourismSource::Religious,
        percent: 100,
    });
    let rule = wonder
        .modifier_rules
        .iter_mut()
        .find(|rule| rule.operations.contains(&modifier))
        .unwrap();
    rule.operations = vec![Operation::AddPercent(Value::Tourism {
        source: TourismSource::Religious,
        percent: 1,
    })];
    r.wonders
        .insert("st_basils_cathedral".into(), wonder.clone());
    r.wonders.insert("second_religious_wonder".into(), wonder);
    g.world.wonders.insert("st_basils_cathedral".into(), home);
    g.world
        .wonders
        .insert("second_religious_wonder".into(), second);
    let sources = culture::tourism_sources(&r, &g, actor);
    assert_eq!(sources.religious, 2020);
    assert_eq!(sources.secular, 500);
    // Each city contributes 2 nominal nonreligious and 10 nominal Religious Tourism.
    // Both religious reductions leave 2 Religious Tourism from each city.
    assert_eq!(culture::tourism_to(&r, &g, actor, target), 800,);
}

#[test]
fn park_is_vertical_and_produces_tourism_before_amenities_settle() {
    let (r, mut g, c, _) = fixture();
    let hex = c6_sim::hex::Hex { q: 5, r: 5 };
    let middle = g.board.id_at(hex).unwrap();
    let vertical = [
        middle,
        g.board.id_at(c6_sim::hex::Hex { q: 6, r: 5 }).unwrap(),
        g.board.id_at(c6_sim::hex::Hex { q: 6, r: 4 }).unwrap(),
        g.board.id_at(c6_sim::hex::Hex { q: 5, r: 6 }).unwrap(),
    ];
    let actor = PlayerId(0);
    let center = g.cities.get(c).unwrap().plot;
    for plot in vertical {
        assert!(g.board.distance(center, plot).unwrap() > 3);
        g.cities.get_mut(c).unwrap().territory.insert(plot);
        let p = g.board.get_mut(plot).unwrap();
        *p = Plot {
            owner: Some(actor),
            appeal: 3,
            ..Plot::default()
        };
    }
    g.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("conservation".into());
    let unit = g.units.insert(Unit {
        owner: actor,
        kind: "naturalist".into(),
        plot: middle,
        charges: 1,
        movement: c6_sim::MovementPoints::from_whole(400),
        ..Unit::default()
    });
    g.players.get_mut(actor).unwrap().units.push(unit);
    let cmd = culture::Command::FoundPark {
        unit,
        city: c,
        plots: vertical,
    };
    let before = query::amenities(&r, &g, c);
    culture::validate(&r, &g, actor, &cmd).unwrap();
    culture::apply(&r, &mut g, actor, cmd);
    // The local modifiers sum to 12, while current Appeal also includes
    // neighboring terrain and the owner's park bonus in this seeded fixture.
    let modifiers: i32 = vertical
        .iter()
        .map(|plot| i32::from(g.board.get(*plot).unwrap().appeal) * 100)
        .sum();
    let current_appeal: i32 = vertical
        .iter()
        .map(|plot| i32::from(c6_sim::geography::appeal_value(&g, *plot)) * 100)
        .sum();
    assert_eq!(modifiers, 1200);
    assert_eq!(current_appeal, 2200);
    assert_eq!(culture::tourism(&r, &g, actor), current_appeal);
    assert_eq!(
        culture::tourism_sources_in_city(&r, &g, actor, c).secular,
        i64::from(current_appeal)
    );
    assert_eq!(culture::park_amenities(&g, c), 0);
    assert_eq!(query::amenities(&r, &g, c), before);
    assert!(!g.units.contains(unit));
}

#[test]
fn park_amenities_refresh_at_activation_and_use_the_four_closest_cities_to_the_south_tip() {
    let mut rules = stock_ruleset();
    rules.resources.get_mut("honey").unwrap().amenity_cities = 1;
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 32,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.board = Board::new(32, 14, true, Plot::default());
    let [owner, neighbor] = [PlayerId(0), PlayerId(1)];
    let cases = [
        (0, 6, owner, 2),
        (4, 6, owner, 1),
        (-4, 6, owner, 1), // Across the wrap seam.
        (0, 11, owner, 1),
        (8, 6, owner, 1), // Beyond six tiles and closer to the park than the west city.
        (-7, 6, owner, 0), // Closer to the host City Center.
        (0, 3, neighbor, 0),
    ]
    .map(|(q, r, owner, delta)| {
        let plot = game.board.id_at(Hex { q, r }).unwrap();
        let id = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population: 1,
            loyalty: 100,
            housing_bonus: 10,
            territory: [plot].into(),
            ..City::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(id);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.city = Some(id);
        (id, delta)
    });
    let [(host, _), .., (east, _), (west, _), _] = cases;
    let plots = [(1, 5), (2, 5), (2, 4), (1, 6)].map(|(q, r)| {
        let plot = game.board.id_at(Hex { q, r }).unwrap();
        game.board.get_mut(plot).unwrap().owner = Some(owner);
        game.cities.get_mut(host).unwrap().territory.insert(plot);
        plot
    });
    game.players
        .get_mut(owner)
        .unwrap()
        .resources
        .insert("honey".into(), 1);
    game.systems
        .culture
        .parks
        .push(culture::Park { city: host, plots });
    assert_eq!(culture::park_amenities(&game, host), 0);
    assert_eq!(query::luxury_amenities(&rules, &game, host), 0);
    let mut sim = c6_sim::Simulator {
        rules: rules.into(),
        game,
    };
    let free_cities = sim
        .game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap();
    sim.game.active_player = neighbor;
    end_park_fixture_activation(&mut sim);
    sim.execute(free_cities, c6_sim::Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, owner);

    for (id, points) in cases {
        assert_eq!(culture::park_amenities(&sim.game, id), points * 100);
    }
    // The first luxury assignment still uses the previous Park balance.
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, host), 1);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, west), 0);
    end_park_fixture_activation(&mut sim);
    end_park_fixture_activation(&mut sim);
    sim.execute(free_cities, c6_sim::Command::EndTurn).unwrap();
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, host), 0);
    assert_eq!(query::luxury_amenities(&sim.rules, &sim.game, west), 1);

    // Match an empire whose west city reused an earlier player-local slot.
    let cities = &mut sim.game.players.get_mut(owner).unwrap().cities;
    cities.swap(4, 5);
    assert_eq!(cities[4..], [west, east]);
    let east_plot = sim.game.board.id_at(Hex { q: 9, r: 6 }).unwrap();
    let state = sim.game.cities.get_mut(east).unwrap();
    let old_plot = state.plot;
    state.plot = east_plot;
    state.territory.remove(&old_plot);
    state.territory.insert(east_plot);
    sim.game.board.get_mut(east_plot).unwrap().city = Some(east);
    sim.game.board.get_mut(east_plot).unwrap().owner = Some(owner);
    sim.game.board.get_mut(old_plot).unwrap().city = None;
    sim.game.board.get_mut(old_plot).unwrap().owner = None;
    end_park_fixture_activation(&mut sim);
    end_park_fixture_activation(&mut sim);
    sim.execute(free_cities, c6_sim::Command::EndTurn).unwrap();
    assert_eq!(culture::park_amenities(&sim.game, east), 0);
    assert_eq!(culture::park_amenities(&sim.game, west), 100);
}

fn end_park_fixture_activation(sim: &mut c6_sim::Simulator) {
    let actor = sim.game.active_player;
    configuration_fixture::repair(sim, actor);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    for city in player.cities.clone() {
        if sim.game.cities.get(city).unwrap().production.is_none() {
            c6_sim::production::select(
                &sim.rules,
                &mut sim.game,
                city,
                Production::Unit("warrior".into()),
            )
            .unwrap();
        }
    }
    sim.execute(actor, c6_sim::Command::EndTurn).unwrap();
}

#[test]
fn rock_band_purchase_uses_owned_city_deployment_and_name_constraint() {
    use c6_sim::action_space::{ActionFamily, Availability};

    let (mut rules, mut game, city, foreign) = fixture();
    let actor = game.active_player;
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("cold_war".into());
    game.players.get_mut(actor).unwrap().faith = 500_000.into();
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let sim = c6_sim::Simulator {
        rules: rules.into(),
        game,
    };
    let view = sim.player_view().unwrap();
    let named = view.action_space().unwrap();
    for (city, name, available) in [
        (city, "Café del Mar", true),
        (city, "\n", false),
        (foreign, "Foreign Band", false),
    ] {
        let order = Command::Purchase {
            city,
            name: name.into(),
        };
        let command = c6_sim::Command::System(SystemCommand::RockBand(order.clone()));
        assert_eq!(
            view.rock_band_availability(&order),
            available.then_some(Availability::Known)
        );
        assert_eq!(view.allows(&command).unwrap(), named.contains(&command));
    }
    let scopes = view.rock_band_scopes();
    assert_eq!(scopes, [rock_bands::DecisionScope::Purchase(city)]);
    assert!(
        view.rock_band_scope_options(rock_bands::DecisionScope::Purchase(foreign))
            .is_empty()
    );
    let families = view.rock_band_scope_options(scopes[0]);
    let [family] = families.as_slice() else {
        panic!("expected one purchase family");
    };
    assert!(
        matches!(&family.choices, ActionFamily::RockBandPurchase(choice) if choice.city == city)
    );
    assert!(view.rock_band_purchase_options(foreign).is_none());
}

#[test]
fn rock_band_concert_advertising_uses_public_venue_facts() {
    use c6_sim::{
        action_space::{ActionFamily, Availability},
        production::ConstructionStatus,
    };

    let (mut rules, mut game, _, foreign) = fixture_in(GameConfig {
        natural_wonder_pool: Some(Vec::new()),
        ..GameConfig::default()
    });
    let actor = game.active_player;
    let host = game.cities.get(foreign).unwrap().owner;
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    configuration_fixture::neutral_government(&mut rules, &mut game, host, [0, 0, 1, 0]);
    game.players
        .get_mut(host)
        .unwrap()
        .civics
        .insert("space_race".into());
    let plot = PlotId(111);
    let tile = game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.feature = None;
    tile.improvement = None;
    district(&mut game, foreign, DistrictKind::Spaceport, plot, &[]);
    let district = game.board.get(plot).unwrap().district.unwrap();
    let unit = game.units.insert(Unit {
        owner: actor,
        kind: "rock_band".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::ONE,
        ..Unit::default()
    });
    game.players.get_mut(actor).unwrap().units.push(unit);
    game.systems.culture.rock_bands.bands.insert(
        unit,
        rock_bands::Band {
            owner: actor,
            name: "The Comets".into(),
            level: 3,
            album_sales: 200,
            promotions: [Promotion::SurfBand].into(),
            offered: vec![],
            performed: [PlotId(112)].into(),
        },
    );
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = c6_sim::Simulator {
        rules: rules.into(),
        game,
    };
    let concert = Command::Concert { unit };
    let command = c6_sim::Command::System(SystemCommand::RockBand(concert.clone()));
    let check = |view: &c6_sim::player_view::PlayerView<'_>, available| {
        let availability = view.rock_band_availability(&concert);
        assert_eq!(
            availability.as_ref(),
            view.action_space().unwrap().availability(&command)
        );
        assert_eq!(
            matches!(availability, Some(Availability::Conditional { .. })),
            available
        );
        assert_eq!(view.allows(&command).unwrap(), available);
        assert_eq!(
            view.rock_band_options(unit).iter().any(|option| {
                matches!(&option.choices, ActionFamily::RockBand(choices) if choices.contains(&concert))
            }),
            available
        );
    };

    let view = sim.player_view().unwrap();
    let public = view
        .entity_knowledge()
        .unwrap()
        .districts
        .current(district)
        .unwrap();
    assert_eq!(public.kind, DistrictKind::Spaceport);
    assert_eq!(public.construction, ConstructionStatus::Complete);
    assert!(view.is_visible(plot));
    let band = view.owned_rock_band(unit).unwrap();
    assert_eq!(band.promotions, [Promotion::SurfBand].into());
    assert_eq!(band.level, 3);
    assert_eq!(band.album_sales, 200);
    assert_eq!(band.performed, [PlotId(112)].into());
    check(&view, false);
    assert_eq!(
        sim.validate(actor, &command).unwrap_err(),
        c6_sim::engine::Error::Invalid("no eligible foreign concert venue".into())
    );

    {
        let mut session = sim.decision_session();
        session
            .execute(
                actor,
                c6_sim::Command::System(SystemCommand::RockBand(Command::Name {
                    unit,
                    name: "The Asteroids".into(),
                })),
            )
            .unwrap();
        check(&session.player_view().unwrap(), false);
    }

    let published = sim.game.systems.entity_knowledge.clone();
    sim.game.systems.entity_knowledge = Default::default();
    check(&sim.player_view().unwrap(), true);
    sim.game.systems.entity_knowledge = published;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&plot);
    check(&sim.player_view().unwrap(), true);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(plot);

    let mut edited = (*sim.rules).clone();
    edited.buildings.get_mut("amphitheater").unwrap().district = DistrictKind::Spaceport;
    let stock = std::mem::replace(&mut sim.rules, edited.into());
    check(&sim.player_view().unwrap(), true);
    let mut authored = (*stock).clone();
    authored.id = "authored-rock-band-test".into();
    sim.rules = authored.into();
    check(&sim.player_view().unwrap(), true);
    sim.rules = stock;

    sim.game
        .systems
        .culture
        .rock_bands
        .bands
        .get_mut(&unit)
        .unwrap()
        .promotions = [Promotion::SpaceRock].into();
    check(&sim.player_view().unwrap(), true);
    assert!(sim.validate(actor, &command).is_ok());

    sim.game
        .players
        .get_mut(host)
        .unwrap()
        .policies
        .insert("music_censorship".into());
    check(&sim.player_view().unwrap(), true);
    assert!(sim.validate(actor, &command).is_err());
    sim.game
        .players
        .get_mut(host)
        .unwrap()
        .policies
        .remove("music_censorship");

    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    check(&sim.player_view().unwrap(), false);
    let venue = sim.game.districts.get_mut(district).unwrap();
    venue.kind = DistrictKind::TheaterSquare;
    venue.construction = ConstructionStatus::Complete;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    check(&sim.player_view().unwrap(), true);
    assert!(sim.validate(actor, &command).is_err());
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("amphitheater".into());
    check(&sim.player_view().unwrap(), true);
    assert!(sim.validate(actor, &command).is_ok());

    sim.game.districts.remove(district);
    sim.game
        .cities
        .get_mut(foreign)
        .unwrap()
        .districts
        .retain(|&id| id != district);
    sim.game.board.get_mut(plot).unwrap().district = None;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    check(&sim.player_view().unwrap(), false);
    sim.game
        .systems
        .culture
        .rock_bands
        .bands
        .get_mut(&unit)
        .unwrap()
        .promotions = [Promotion::MusicFestival].into();
    check(&sim.player_view().unwrap(), true);
    assert!(sim.validate(actor, &command).is_err());
    sim.game.systems.culture.parks.push(culture::Park {
        city: foreign,
        plots: [plot, PlotId(112), PlotId(113), PlotId(114)],
    });
    check(&sim.player_view().unwrap(), true);
    assert!(sim.validate(actor, &command).is_ok());

    sim.game.units.get_mut(unit).unwrap().kind = "builder".into();
    assert!(sim.player_view().unwrap().owned_rock_band(unit).is_none());
}

#[test]
fn rock_band_decisions_rng_venue_and_retirement() {
    use c6_sim::{action_space::ActionFamily, congress::VotingSession};

    let (r, mut g, c, foreign) = fixture();
    let actor = PlayerId(0);
    {
        let p = g.players.get_mut(actor).unwrap();
        p.faith = 500000.into();
        p.civics.insert("cold_war".into());
        p.civics.insert("cultural_hegemony".into());
        p.government = "democracy".into();
        p.government_history = c6_sim::government::initial_history(&p.government);
        p.last_adopted_government_by_tier =
            c6_sim::government::initial_tier_history(&r, &p.government);
    }
    let purchase = Command::Purchase {
        city: c,
        name: "Public Rules".into(),
    };
    rock_bands::validate(&r, &g, actor, &purchase).unwrap();
    rock_bands::apply(&r, &mut g, actor, purchase);
    assert_eq!(rock_bands::purchase_cost(&r, &g, actor), 70000);
    let unit = *g.systems.culture.rock_bands.bands.keys().next().unwrap();
    let sampled = g.systems.culture.rock_bands.bands[&unit].offered.clone();
    assert_eq!(sampled.len(), 3);
    let mut sim = c6_sim::Simulator {
        rules: std::sync::Arc::new(r.clone()),
        game: g,
    };
    let rng = sim.game.rng.clone();
    sim.game.players.get_mut(actor).unwrap().free_configuration = true;
    configuration_fixture::select(&mut sim, actor, &["future_victory_culture"]);
    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::ZERO;
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.pending_rock_band_promotion_choices(unit)
            .collect::<Vec<_>>(),
        rock_bands::PROMOTIONS
    );
    assert!(
        view.rock_band_options(unit)
            .iter()
            .all(|option| !matches!(&option.choices, ActionFamily::RockBand(_)))
    );

    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::ONE;
    sim.game.phase = Phase::WorldCongress(VotingSession::Regular);
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.pending_rock_band_promotion_choices(unit)
            .collect::<Vec<_>>(),
        rock_bands::PROMOTIONS
    );
    assert!(view.rock_band_options(unit).is_empty());
    assert_eq!(view.owned_rock_band(unit).unwrap().offered, sampled);
    sim.game.phase = Phase::Decisions;

    let view = sim.player_view().unwrap();
    let options = view.rock_band_options(unit);
    assert!(options.iter().any(
        |option| matches!(&option.choices, ActionFamily::RockBand(promotions)
        if promotions.len() == 12)
    ));
    assert!(
        options
            .iter()
            .any(|option| matches!(&option.choices, ActionFamily::RockBandName(_)))
    );
    assert!(view.rock_band_options(UnitId(u32::MAX)).is_empty());
    assert!(
        view.pending_rock_band_promotion_choices(UnitId(u32::MAX))
            .next()
            .is_none()
    );
    let host = PlayerId(1);
    let plot = sim.game.units.get(unit).unwrap().plot;
    sim.game.players.get_mut(host).unwrap().visible.insert(plot);
    sim.game.active_player = host;
    let rival_view = sim.player_view().unwrap();
    assert!(rival_view.is_visible(plot));
    assert!(rival_view.owned_rock_band(unit).is_none());
    assert!(
        rival_view
            .pending_rock_band_promotion_choices(unit)
            .next()
            .is_none()
    );
    sim.game.active_player = actor;

    sim.game.players.get_mut(actor).unwrap().free_configuration = true;
    configuration_fixture::select(&mut sim, actor, &[]);
    assert_eq!(
        sim.game.systems.culture.rock_bands.bands[&unit].offered,
        sampled
    );
    assert_eq!(
        sim.player_view()
            .unwrap()
            .pending_rock_band_promotion_choices(unit)
            .collect::<Vec<_>>(),
        rock_bands::PROMOTIONS
            .into_iter()
            .filter(|promotion| sampled.contains(promotion))
            .collect::<Vec<_>>()
    );
    assert_eq!(sim.game.rng, rng);
    sim.game.players.get_mut(actor).unwrap().free_configuration = true;
    configuration_fixture::select(&mut sim, actor, &["future_victory_culture"]);
    let mut r = (*sim.rules).clone();
    let mut g = sim.game;
    g.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::from_whole(400);
    let promote = Command::Promote {
        unit,
        promotion: Promotion::GlamRock,
    };
    rock_bands::validate(&r, &g, actor, &promote).unwrap();
    rock_bands::apply(&r, &mut g, actor, promote);
    let plot = PlotId(111);
    district(
        &mut g,
        foreign,
        DistrictKind::TheaterSquare,
        plot,
        &["amphitheater", "broadcast_center"],
    );
    let u = g.units.get_mut(unit).unwrap();
    u.plot = plot;
    u.movement = c6_sim::MovementPoints::from_whole(400);
    assert_eq!(rock_bands::venue(&r, &g, unit).unwrap().base_tourism, 1000);
    assert_eq!(rock_bands::venue(&r, &g, unit).unwrap().level_bonus, 2);
    configuration_fixture::neutral_government(&mut r, &mut g, host, [0, 0, 1, 1]);
    g.players
        .get_mut(host)
        .unwrap()
        .civics
        .insert("space_race".into());
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let before = g.rng.clone();
    let serialized = serde_json::to_string(&g).unwrap();
    let mut replay: Game = serde_json::from_str(&serialized).unwrap();
    let concert = Command::Concert { unit };
    let command = c6_sim::Command::System(SystemCommand::RockBand(concert.clone()));
    let mut engine = c6_sim::Simulator {
        rules: std::sync::Arc::new(r.clone()),
        game: replay.clone(),
    };
    let mut censored = c6_sim::Simulator {
        rules: engine.rules.clone(),
        game: replay.clone(),
    };
    censored
        .game
        .players
        .get_mut(host)
        .unwrap()
        .policies
        .insert("music_censorship".into());
    for sim in [&engine, &censored] {
        let view = sim.player_view().unwrap();
        assert_eq!(
            view.owned_rock_band(unit).unwrap().promotions,
            [Promotion::GlamRock].into()
        );
        let named = view.action_space().unwrap();
        assert_eq!(
            view.rock_band_availability(&concert).as_ref(),
            named.availability(&command)
        );
        assert!(view.allows(&command).unwrap());
        assert!(view.rock_band_options(unit).iter().any(|option| matches!(&option.choices, ActionFamily::RockBand(choices) if choices.contains(&concert))));
        assert!(matches!(
            view.rock_band_availability(&concert),
            Some(c6_sim::action_space::Availability::Conditional { .. })
        ));
    }
    let censored_before = censored.snapshot_json().unwrap();
    let rejection = rock_bands::validate(&r, &censored.game, actor, &concert).unwrap_err();
    assert_eq!(
        censored.execute(actor, command.clone()).unwrap_err(),
        c6_sim::engine::Error::Invalid(rejection.clone())
    );
    assert_eq!(
        rock_bands::apply(&r, &mut censored.game, actor, concert.clone()),
        [format!("rejected Rock Band command: {rejection}")]
    );
    assert_eq!(censored.snapshot_json().unwrap(), censored_before);
    engine.validate(actor, &command).unwrap();
    assert_eq!(engine.game.rng, before);
    let report = engine.execute(actor, command).unwrap();

    let other = PlayerId(2);
    let mut flower = c6_sim::Simulator {
        rules: std::sync::Arc::new(r.clone()),
        game: g.clone(),
    };
    flower.game.world.era = Era::Atomic;
    flower
        .game
        .systems
        .environment
        .eras
        .entry(actor)
        .or_default()
        .age = c6_sim::environment::Age::Dark;
    flower
        .game
        .players
        .get_mut(actor)
        .unwrap()
        .free_configuration = true;
    configuration_fixture::select(
        &mut flower,
        actor,
        &["flower_power", "future_victory_culture"],
    );
    let warrior = Production::Unit("warrior".into());
    let galley = Production::Unit("galley".into());
    assert_eq!(
        c6_sim::query::production_cost_in_city(&r, &flower.game, c, &warrior).unwrap(),
        c6_sim::query::production_cost_in_city(&r, &g, c, &warrior).unwrap(),
    );
    assert_eq!(
        c6_sim::query::production_cost_in_city(&r, &flower.game, c, &galley),
        c6_sim::query::production_cost_in_city(&r, &g, c, &galley),
    );
    let mut without_discount = r.clone();
    without_discount
        .governments
        .get_mut("democracy")
        .unwrap()
        .abilities
        .gold_purchase_discount = 0;
    for order in [&warrior, &galley] {
        let price = |rules, game| {
            c6_sim::query::purchase_cost(rules, game, actor, c, order, false).unwrap()
        };
        // Flower Power adds the undiscounted cost while Democracy keeps its
        // original discount on the same base.
        assert_eq!(
            price(&r, &flower.game),
            price(&r, &g) + price(&without_discount, &g),
        );
    }
    let active = flower.game.cities.get_mut(c).unwrap();
    let previous_order = active.production.replace(warrior.clone());
    assert_eq!(
        c6_sim::query::city_yields(&r, &flower.game, c).production,
        0
    );
    flower.game.cities.get_mut(c).unwrap().production = previous_order;
    assert_eq!(
        culture::naturalist_cost(&r, &flower.game, actor),
        2 * culture::naturalist_cost(&r, &g, actor)
    );
    assert_eq!(
        rock_bands::purchase_cost(&r, &flower.game, actor),
        rock_bands::purchase_cost(&r, &g, actor)
    );
    let mut wartime = flower.game.clone();
    wartime.diplomacy.relation_mut(host, other).at_war = true;
    let mut defended = flower.game.clone();
    let host_player = defended.players.get_mut(host).unwrap();
    host_player.civics.insert("exodus_imperative".into());
    host_player.policies.insert("future_counter_culture".into());
    assert!(
        c6_sim::ordinary_content::active_policy_keys(&r, &defended, host)
            .any(|key| key == "future_counter_culture")
    );
    for variant in [&mut flower.game, &mut wartime, &mut defended] {
        rock_bands::validate(&r, variant, actor, &concert).unwrap();
        rock_bands::apply(&r, variant, actor, concert.clone());
    }
    rock_bands::validate(&r, &g, actor, &concert).unwrap();
    rock_bands::apply(&r, &mut g, actor, concert.clone());
    let events = rock_bands::apply(&r, &mut replay, actor, concert);
    assert!(report.events.starts_with(&events));
    assert_eq!(
        serde_json::to_string(&g).unwrap(),
        serde_json::to_string(&replay).unwrap()
    );
    assert_ne!(g.rng.gameplay, before.gameplay);
    assert_eq!(g.rng.policy, before.policy);
    let result = &g.systems.culture.rock_bands.concerts[0];
    let mut expected_rng = before.clone();
    assert_eq!(
        result.stars,
        rock_bands::performance_stars(&mut expected_rng.gameplay, 3)
    );
    // Hallyu offers every remaining promotion without sampling the class.
    assert_eq!(engine.game.rng, expected_rng);
    assert_eq!(
        serde_json::to_value(&engine.game.systems.culture.rock_bands).unwrap(),
        serde_json::to_value(&g.systems.culture.rock_bands).unwrap()
    );
    assert_eq!(
        engine.game.systems.culture.tourism_by_target,
        g.systems.culture.tourism_by_target
    );
    assert_eq!(g.units.contains(unit), !result.retired);
    assert!(result.tourism > 0);
    assert_eq!(
        flower.game.systems.culture.tourism_by_target[&actor][&host],
        result.tourism * 2
    );
    assert!(!flower.game.systems.culture.tourism_by_target[&actor].contains_key(&other));
    assert_eq!(
        wartime.systems.culture.tourism_by_target,
        g.systems.culture.tourism_by_target
    );
    assert_eq!(
        defended.systems.culture.tourism_by_target,
        flower.game.systems.culture.tourism_by_target
    );
    assert_eq!(flower.game.rng, g.rng);
    assert_eq!(
        g.systems.culture.tourism_by_target[&actor][&PlayerId(1)],
        result.tourism
    );
}
#[test]
fn culture_view_hides_foreign_works_and_city_removal_preserves_ids() {
    let (r, mut g, c, foreign) = fixture();
    g.systems
        .culture
        .works
        .push(work(c, "palace", 0, WorkKind::Writing, "ours", PlayerId(0)));
    g.systems.culture.works.push(work(
        foreign,
        "palace",
        0,
        WorkKind::Music,
        "theirs",
        PlayerId(1),
    ));
    let mut sim = c6_sim::Simulator {
        rules: r.into(),
        game: g,
    };
    let view = sim.player_view().unwrap();
    assert_eq!(view.culture_work_ids().collect::<Vec<_>>(), [0]);
    culture::on_city_removed(&mut sim.game, c);
    assert_eq!(sim.player_view().unwrap().culture_work_ids().next(), None);
    assert_eq!(sim.game.systems.culture.works.len(), 2);
    assert_eq!(sim.game.systems.culture.works[1].creator, "theirs");
}
#[test]
fn performance_outcomes_cover_disbanding_and_tourism_government_rules() {
    let mut rng = c6_sim::rng::Rng::new(1);
    let outcomes: (Vec<_>, Vec<_>) = (0..100)
        .map(|_| rock_bands::performance_stars(&mut rng, 1))
        .partition(|&stars| stars <= 2);
    assert!(!outcomes.0.is_empty() && !outcomes.1.is_empty());
    assert_eq!(
        culture::government_tourism_percent("democracy", "communism"),
        -40
    );
    assert_eq!(
        culture::government_tourism_percent("democracy", "monarchy"),
        -20
    );
    assert_eq!(
        culture::government_tourism_percent("monarchy", "merchant_republic"),
        0
    );
}

#[test]
fn rock_band_stock_draw_uses_integer_weights_and_checks_high_stars_first() {
    use c6_sim::rng::Rng;

    // Each seed straddles a boundary in the cumulative weights for effective
    // level 1 (196 tickets) or 8 (216 tickets). Check that only one draw occurs.
    for (level, seed, stars, next_state) in [
        (1, 39, 6, 87_433_940),
        (1, 292, 5, 103_916_685),
        (1, 195, 5, 437_120_320),
        (1, 51, 4, 444_714_992),
        (1, 5, 4, 1_222_621_274),
        (1, 114, 3, 1_246_698_691),
        (1, 115, 3, 2_350_213_936),
        (1, 80, 2, 2_381_886_025),
        (1, 81, 2, 3_485_401_270),
        (1, 46, 1, 3_517_073_359),
        (8, 18, 6, 2_683_417_571),
        (8, 271, 5, 2_699_900_316),
        (8, 229, 5, 3_596_900_282),
        (8, 85, 4, 3_604_494_954),
        (8, 101, 4, 4_080_869_690),
        (8, 66, 3, 4_112_541_779),
        (8, 105, 3, 4_199_963_374),
        (8, 70, 2, 4_231_635_463),
        (8, 35, 2, 4_263_307_552),
        (8, 144, 1, 4_287_384_969),
    ] {
        let mut rng = Rng::stock_gameplay(seed);
        assert_eq!(rock_bands::performance_stars(&mut rng, level), stars);
        assert_eq!(rng.state, next_state);
    }
}

fn purchase_test_band(rules: &Ruleset, game: &mut Game, city: CityId) -> UnitId {
    let owner = game.cities.get(city).unwrap().owner;
    let player = game.players.get_mut(owner).unwrap();
    player.faith = 100_000.into();
    player.civics.insert("cold_war".into());
    let purchase = Command::Purchase {
        city,
        name: "Public Rules".into(),
    };
    rock_bands::validate(rules, game, owner, &purchase).unwrap();
    rock_bands::apply(rules, game, owner, purchase);
    *game
        .systems
        .culture
        .rock_bands
        .bands
        .keys()
        .next_back()
        .unwrap()
}

#[test]
fn rock_band_can_perform_with_pending_promotions_and_preserves_them() {
    let (mut rules, mut game, home, foreign) = fixture();
    let actor = game.cities.get(home).unwrap().owner;
    configuration_fixture::neutral_government(&mut rules, &mut game, actor, [0, 0, 0, 0]);
    let band = purchase_test_band(&rules, &mut game, home);
    let plot = PlotId(111);
    district(
        &mut game,
        foreign,
        DistrictKind::TheaterSquare,
        plot,
        &["amphitheater"],
    );
    let unit = game.units.get_mut(band).unwrap();
    unit.plot = plot;
    unit.movement = c6_sim::MovementPoints::ONE;
    game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(0);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);

    let concert = Command::Concert { unit: band };
    let mut sim = c6_sim::Simulator {
        rules: rules.into(),
        game,
    };
    let command = c6_sim::Command::System(SystemCommand::RockBand(concert.clone()));
    let before = &sim.game.systems.culture.rock_bands.bands[&band];
    let offered = before.offered.clone();
    let era_score = sim.game.players.get(actor).unwrap().era_score;
    let view = sim.player_view().unwrap();
    assert!(
        view.pending_rock_band_promotion_choices(band)
            .next()
            .is_some()
    );
    assert!(view.allows(&command).unwrap());
    sim.execute(actor, command).unwrap();

    let bands = &sim.game.systems.culture.rock_bands;
    let after = &bands.bands[&band];
    assert_eq!(bands.concerts[0].stars, 6);
    assert_eq!(after.offered, offered);
    assert_eq!(after.level, 2);
    assert_eq!(after.album_sales, 200);
    assert!(after.performed.contains(&plot));
    assert_eq!(sim.game.rng.gameplay.state, 12_345);
    assert!(sim.game.units.get(band).unwrap().movement.is_empty());
    assert_eq!(
        sim.game.players.get(actor).unwrap().era_score,
        era_score + 3
    );
    sim.game.units.get_mut(band).unwrap().movement = c6_sim::MovementPoints::ONE;
    let snapshot = sim.snapshot_json().unwrap();
    assert_eq!(
        rock_bands::validate(&sim.rules, &sim.game, actor, &concert).unwrap_err(),
        "Rock Band has already performed on this tile"
    );
    assert_eq!(snapshot, sim.snapshot_json().unwrap());
}

#[test]
fn rock_band_concert_history_awards_each_players_first_even_on_retirement() {
    let (rules, mut game, home, foreign) = fixture();
    let host_plots = [PlotId(111), PlotId(101)];
    for (home, foreign, plot) in [
        (home, foreign, host_plots[0]),
        (foreign, home, host_plots[1]),
    ] {
        district(
            &mut game,
            foreign,
            DistrictKind::TheaterSquare,
            plot,
            &["amphitheater"],
        );
        let actor = game.cities.get(home).unwrap().owner;
        let start_score = game.players.get(actor).unwrap().era_score;
        let first = if actor == PlayerId(0) { 3 } else { 2 };
        for expected_points in [first, 0] {
            let band = purchase_test_band(&rules, &mut game, home);
            let unit = game.units.get_mut(band).unwrap();
            unit.plot = plot;
            unit.movement = c6_sim::MovementPoints::ONE;
            game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(144);
            let command = Command::Concert { unit: band };
            rock_bands::validate(&rules, &game, actor, &command).unwrap();
            let points_before = game.players.get(actor).unwrap().era_score;
            rock_bands::apply(&rules, &mut game, actor, command);
            assert!(!game.units.contains(band));
            assert_eq!(
                game.players.get(actor).unwrap().era_score,
                points_before + expected_points
            );
        }
        assert_eq!(
            game.players.get(actor).unwrap().era_score,
            start_score + first
        );
    }
}

#[test]
fn stock_fatal_rock_band_concert_holds_slot_and_checks_owner_defeat() {
    for founded in [true, false] {
        let (_, mut game, home, foreign) = fixture();
        let rules = Ruleset::stock();
        for city in [home, foreign] {
            let state = game.cities.get(city).unwrap();
            let (owner, center) = (state.owner, state.plot);
            game.players.get_mut(owner).unwrap().capital_identity =
                Some(c6_sim::capital::CapitalIdentity {
                    first_founded_plot: center,
                    domination_city: city,
                });
            district(&mut game, city, DistrictKind::CityCenter, center, &[]);
        }
        let plot = PlotId(111);
        district(
            &mut game,
            foreign,
            DistrictKind::TheaterSquare,
            plot,
            &["amphitheater"],
        );
        let actor = if founded { PlayerId(0) } else { PlayerId(2) };
        let player = game.players.get_mut(actor).unwrap();
        for unit in std::mem::take(&mut player.units) {
            game.units.remove(unit).unwrap();
        }
        let band = if founded {
            purchase_test_band(&rules, &mut game, home)
        } else {
            // This scenario starts a major with a Rock Band in place of its opening units.
            let band = game.units.insert(Unit {
                owner: actor,
                kind: "rock_band".into(),
                plot,
                hp: 100,
                ..Unit::default()
            });
            game.players.get_mut(actor).unwrap().units.push(band);
            game.systems.culture.rock_bands.bands.insert(
                band,
                rock_bands::Band {
                    owner: actor,
                    name: "Public Rules".into(),
                    level: 1,
                    album_sales: 0,
                    promotions: Default::default(),
                    offered: vec![],
                    performed: Default::default(),
                },
            );
            game.active_player = actor;
            band
        };
        let unit = game.units.get_mut(band).unwrap();
        unit.plot = plot;
        unit.movement = c6_sim::MovementPoints::ONE;
        game.systems
            .culture
            .rock_bands
            .bands
            .get_mut(&band)
            .unwrap()
            .promotions
            .insert(Promotion::PopStar);
        c6_sim::visibility::refresh_visibility(&rules, &mut game);
        let mut sim = c6_sim::Simulator::new(rules.into(), game).unwrap();
        assert!(grant_research(&sim.rules, &mut sim.game, actor, "code_of_laws", true).unwrap());
        sim.execute(
            actor,
            c6_sim::Command::SetPolicies {
                policies: vec!["discipline".into(), "urban_planning".into()],
            },
        )
        .unwrap();
        assert_eq!(sim.game.players.get(actor).unwrap().units, [band]);
        sim.game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(144);
        let command =
            c6_sim::Command::System(SystemCommand::RockBand(Command::Concert { unit: band }));
        let report = sim.execute(actor, command).unwrap();
        // Free Cities follow the third major in the turn order.
        let next = if founded { actor } else { PlayerId(3) };
        assert_eq!(
            report.next_player,
            Some(next),
            "founded={founded}, winner={:?}, events={:?}",
            sim.game.world.winner,
            report.events
        );
        assert_eq!(report.round, 1);
        assert_eq!(sim.game.players.get(actor).unwrap().alive, founded);
        assert!(!sim.game.units.contains(band));
        let bands = &sim.game.systems.culture.rock_bands;
        assert!(!bands.bands.contains_key(&band));
        assert_eq!(bands.concerts.len(), 1);
        assert_eq!(bands.concerts[0].unit, band);
        assert!(bands.concerts[0].retired);
        assert_eq!(
            bands.promotion_selection_counts[&actor][&Promotion::PopStar],
            1
        );
        let owner = actor.0.to_string();
        let units = serde_json::to_value(&sim.game.units).unwrap();
        let held_slot = units["owner_rosters"][&owner]["slots"]
            .as_array()
            .unwrap()
            .iter()
            .position(|entry| entry["id"] == serde_json::json!(band))
            .unwrap();
        assert_eq!(
            units["owner_rosters"][&owner]["slots"][held_slot]["unit"]["kind"],
            "rock_band"
        );
        if founded {
            super::owner_activation::next_activation(&mut sim, actor);
            let units = serde_json::to_value(&sim.game.units).unwrap();
            assert!(units["owner_rosters"][&owner]["slots"][held_slot].is_null());
        }
    }
}

#[test]
fn rock_band_spillover_and_gold_round_separately_before_retirement() {
    let (rules, mut game, home, foreign) = fixture();
    let [actor, host, nearby] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    let plot = PlotId(111);
    district(
        &mut game,
        foreign,
        DistrictKind::TheaterSquare,
        plot,
        &["amphitheater"],
    );
    for neighbor in game.board.neighbors(plot).into_iter().take(2) {
        let city = game.cities.insert(City {
            owner: nearby,
            founder: nearby,
            plot: neighbor,
            ..City::default()
        });
        game.players.get_mut(nearby).unwrap().cities.push(city);
    }
    let band = purchase_test_band(&rules, &mut game, home);
    let unit = game.units.get_mut(band).unwrap();
    unit.plot = plot;
    unit.movement = c6_sim::MovementPoints::ONE;
    game.systems
        .culture
        .rock_bands
        .bands
        .get_mut(&band)
        .unwrap()
        .promotions = [Promotion::GoesTo11, Promotion::PopStar].into();
    game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(144);
    game.players.get_mut(actor).unwrap().government_phase =
        c6_sim::government::GovernmentPhase::Anarchy {
            remaining_owner_settlements: 1,
        };
    let gold = game.players.get(actor).unwrap().gold.cents();
    let command = Command::Concert { unit: band };
    rock_bands::validate(&rules, &game, actor, &command).unwrap();
    rock_bands::apply(&rules, &mut game, actor, command);

    let concert = &game.systems.culture.rock_bands.concerts[0];
    assert!(concert.retired);
    assert_eq!(concert.stars, 1);
    assert!(!game.units.contains(band));
    assert_eq!(concert.tourism, 18_700);
    let pressure = &game.systems.culture.tourism_by_target[&actor];
    assert_eq!(pressure[&host], 18_700);
    assert_eq!(pressure[&nearby], 9_300);
    assert_eq!(game.players.get(actor).unwrap().gold.cents() - gold, 4_600);
}

#[test]
fn religious_rock_adds_exact_pressure_only_for_the_performers_founded_religion() {
    let (rules, mut game, home, foreign) = fixture();
    let (actor, host) = (PlayerId(0), PlayerId(1));
    let band = purchase_test_band(&rules, &mut game, home);
    let faith = game.world.religions.insert(Religion {
        founder: actor,
        holy_city: Some(home),
        ..Default::default()
    });
    let rival_faith = game.world.religions.insert(Religion {
        founder: host,
        holy_city: Some(foreign),
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().religion = Some(faith);
    let city = game.cities.get_mut(foreign).unwrap();
    city.religious_pressure = [(faith, 10), (rival_faith, 300)].into();
    city.religious_pressure_subunits = [(faith, 2), (rival_faith, 7)].into();
    city.religion_followers = [(rival_faith, 4)].into();
    game.systems
        .culture
        .rock_bands
        .bands
        .get_mut(&band)
        .unwrap()
        .promotions
        .insert(Promotion::ReligiousRock);

    for (plot, district_kind, building) in [
        (PlotId(111), DistrictKind::TheaterSquare, "amphitheater"),
        (PlotId(112), DistrictKind::EntertainmentComplex, "arena"),
    ] {
        district(&mut game, foreign, district_kind, plot, &[building]);
        let unit = game.units.get_mut(band).unwrap();
        unit.plot = plot;
        unit.movement = c6_sim::MovementPoints::ONE;
        game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(2);
        let concert = Command::Concert { unit: band };
        rock_bands::validate(&rules, &game, actor, &concert).unwrap();
        if plot == PlotId(111) {
            let mut other_religion = game.clone();
            other_religion.players.get_mut(actor).unwrap().religion = Some(rival_faith);
            other_religion
                .cities
                .get_mut(foreign)
                .unwrap()
                .religion_followers
                .clear();
            rock_bands::apply(&rules, &mut other_religion, actor, concert.clone());
            assert_eq!(
                other_religion
                    .cities
                    .get(foreign)
                    .unwrap()
                    .religious_pressure[&rival_faith],
                300
            );
        }
        rock_bands::apply(&rules, &mut game, actor, concert);
        let city = game.cities.get(foreign).unwrap();
        assert_eq!(c6_sim::religion::majority(city), Some(faith));
        assert_eq!(city.religious_pressure[&faith], 673);
        assert_eq!(city.religious_pressure_subunits[&faith], 10);
    }
    let conversions: Vec<_> = game
        .flow
        .pending_events
        .iter()
        .filter_map(|event| {
            if let c6_sim::engine::GameEvent::ReligionConverted {
                actor,
                city,
                religion,
                ..
            } = event
            {
                Some((*actor, *city, *religion))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(conversions, [(None, foreign, faith)]);
}

#[test]
fn rock_band_success_samples_all_promotions_and_carries_prior_album_sales() {
    let (rules, mut game, home, foreign) = fixture();
    let actor = game.cities.get(home).unwrap().owner;
    let band = purchase_test_band(&rules, &mut game, home);
    game.systems
        .culture
        .rock_bands
        .bands
        .get_mut(&band)
        .unwrap()
        .offered = vec![Promotion::Roadies];
    game.units.get_mut(band).unwrap().movement = c6_sim::MovementPoints::ONE;
    let promote = Command::Promote {
        unit: band,
        promotion: Promotion::Roadies,
    };
    rock_bands::validate(&rules, &game, actor, &promote).unwrap();
    rock_bands::apply(&rules, &mut game, actor, promote);

    let venues = [
        (PlotId(111), DistrictKind::TheaterSquare, "amphitheater"),
        (PlotId(112), DistrictKind::EntertainmentComplex, "arena"),
    ];
    for ((plot, kind, building), (seed, stars, tourism, sales)) in venues
        .into_iter()
        .zip([(0, 6, 75_000, 200), (2, 3, 68_700, 250)])
    {
        district(&mut game, foreign, kind, plot, &[building]);
        let unit = game.units.get_mut(band).unwrap();
        unit.plot = plot;
        unit.movement = c6_sim::MovementPoints::ONE;
        game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(seed);
        let concert = Command::Concert { unit: band };
        rock_bands::validate(&rules, &game, actor, &concert).unwrap();
        rock_bands::apply(&rules, &mut game, actor, concert);
        let state = &game.systems.culture.rock_bands;
        let result = state.concerts.last().unwrap();
        assert_eq!((result.stars, result.tourism), (stars, tourism));
        assert_eq!(state.bands[&band].album_sales, sales);
        assert_eq!(
            state.bands[&band].offered,
            [
                Promotion::ReggaeRock,
                Promotion::SpaceRock,
                Promotion::AlbumCoverArt
            ]
        );
        assert_eq!(
            game.rng.gameplay.state,
            if stars == 6 {
                2_518_396_845
            } else {
                2_207_042_835
            }
        );
    }
}

#[test]
fn rock_band_venue_adds_installed_buildings_but_requires_an_intact_venue_source() {
    let (rules, mut game, home, foreign) = fixture();
    let band = purchase_test_band(&rules, &mut game, home);
    let plot = PlotId(111);
    district(
        &mut game,
        foreign,
        DistrictKind::Acropolis,
        plot,
        &["amphitheater", "film_studio"],
    );
    let tile = game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    let district = tile.district.unwrap();
    let unit = game.units.get_mut(band).unwrap();
    unit.plot = plot;
    unit.movement = c6_sim::MovementPoints::ONE;
    game.systems
        .culture
        .rock_bands
        .bands
        .get_mut(&band)
        .unwrap()
        .promotions
        .insert(Promotion::GlamRock);
    let venue = |game: &Game| {
        rock_bands::venue(&rules, game, band).map(|v| (v.base_tourism, v.level_bonus))
    };

    let buildings = &mut game.districts.get_mut(district).unwrap().buildings;
    buildings.set_pillaged("film_studio", true);
    assert_eq!(venue(&game), Some((1000, 2)));
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(venue(&game), Some((1000, 2)));
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("amphitheater", true);
    assert_eq!(venue(&game), None);
}

#[test]
fn music_festival_admits_concerts_on_canonical_natural_wonders() {
    use c6_sim::geography::{NaturalWonder, natural_wonder_at, place_wonder};

    let (rules, mut game, home, foreign) = fixture_in(GameConfig {
        natural_wonder_pool: Some(Vec::new()),
        ..GameConfig::default()
    });
    let owner = game.cities.get(home).unwrap().owner;
    let host = game.cities.get(foreign).unwrap().owner;
    let plot = game
        .board
        .ids()
        .find(|&plot| {
            let tile = game.board.get(plot).unwrap();
            tile.owner.is_none()
                && tile.wonder.is_none()
                && tile.resource.is_none()
                && !query::is_water(tile)
                && !game.units.iter().any(|(_, unit)| unit.plot == plot)
                && natural_wonder_at(&game, plot).is_none()
                && !game.systems.npc.villages.contains(&plot)
        })
        .unwrap();
    let wonder = place_wonder(&mut game, NaturalWonder::FountainOfYouth, [plot].into()).unwrap();
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(host);
    tile.wonder = None;
    game.cities.get_mut(foreign).unwrap().territory.insert(plot);

    let band = purchase_test_band(&rules, &mut game, home);
    let unit = game.units.get_mut(band).unwrap();
    unit.plot = plot;
    unit.movement = c6_sim::MovementPoints::from_whole(3);
    let band_state = game
        .systems
        .culture
        .rock_bands
        .bands
        .get_mut(&band)
        .unwrap();
    band_state.offered.clear();
    assert!(rock_bands::venue(&rules, &game, band).is_none());
    game.systems
        .culture
        .rock_bands
        .bands
        .get_mut(&band)
        .unwrap()
        .promotions
        .insert(Promotion::MusicFestival);

    let venue = rock_bands::venue(&rules, &game, band).unwrap();
    assert_eq!((venue.city, venue.target), (foreign, host));
    assert_eq!((venue.base_tourism, venue.level_bonus), (1000, 1));
    let concert = Command::Concert { unit: band };
    rock_bands::validate(&rules, &game, owner, &concert).unwrap();

    let adjacent = game.board.neighbors(plot);
    game.systems.culture.parks.push(culture::Park {
        city: foreign,
        plots: [plot, adjacent[0], adjacent[1], adjacent[2]],
    });
    let combined = rock_bands::venue(&rules, &game, band).unwrap();
    assert_eq!((combined.base_tourism, combined.level_bonus), (2000, 2));
    game.systems.culture.parks.clear();

    game.systems.geography.wonders.remove(&wonder);
    game.board.get_mut(plot).unwrap().wonder = Some("fountain_of_youth".into());
    assert!(rock_bands::validate(&rules, &game, owner, &concert).is_err());
}

#[test]
fn music_censorship_ejects_foreign_rock_bands_on_policy_adoption() {
    let (mut rules, mut game, home, foreign) = fixture();
    let visitor = game.cities.get(home).unwrap().owner;
    let host = game.cities.get(foreign).unwrap().owner;
    let foreign_band = purchase_test_band(&rules, &mut game, home);
    let host_band = purchase_test_band(&rules, &mut game, foreign);
    let origin = PlotId(111);
    let mut neighbors = game.board.neighbors(origin);
    neighbors.sort_unstable();
    let landing = neighbors
        .iter()
        .copied()
        .find(|&plot| {
            game.board.get(plot).is_some_and(|tile| tile.city.is_none())
                && !game.units.iter().any(|(_, unit)| unit.plot == plot)
                && c6_sim::geography::natural_wonder_at(&game, plot).is_none()
        })
        .unwrap();
    for plot in neighbors
        .iter()
        .copied()
        .filter(|&plot| plot != landing)
        .chain([origin])
    {
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.owner = Some(host);
        game.cities.get_mut(foreign).unwrap().territory.insert(plot);
    }
    *game.board.get_mut(landing).unwrap() = Plot {
        terrain: Terrain::Grassland,
        ..Plot::default()
    };
    game.board.set_river(landing, origin, false);
    game.board.set_cliff(landing, origin, false);
    let unit = game.units.get_mut(foreign_band).unwrap();
    unit.plot = origin;
    unit.movement = c6_sim::MovementPoints::from_whole(3);
    let own_band_plot = game.units.get(host_band).unwrap().plot;
    let band_facts =
        serde_json::to_value(&game.systems.culture.rock_bands.bands[&foreign_band]).unwrap();

    configuration_fixture::neutral_government(&mut rules, &mut game, visitor, [0, 0, 0, 0]);
    configuration_fixture::neutral_government(&mut rules, &mut game, host, [0, 0, 1, 0]);
    let player = game.players.get_mut(host).unwrap();
    player.civics.insert("space_race".into());
    player.free_configuration = true;
    game.active_player = host;
    let mut sim = c6_sim::Simulator {
        rules: std::sync::Arc::new(rules),
        game,
    };
    assert_eq!(
        rock_bands::may_enter(&sim.rules, &sim.game, foreign_band, origin),
        Some(true)
    );
    let report = sim
        .execute(
            host,
            c6_sim::Command::SetPolicies {
                policies: vec!["music_censorship".into()],
            },
        )
        .unwrap();
    assert_eq!(
        report
            .events
            .iter()
            .filter(|event| event.contains("Rock Band was expelled"))
            .count(),
        1
    );
    assert_eq!(sim.game.units.get(foreign_band).unwrap().plot, landing);
    assert_eq!(sim.game.units.get(host_band).unwrap().plot, own_band_plot);
    assert_eq!(
        serde_json::to_value(&sim.game.systems.culture.rock_bands.bands[&foreign_band]).unwrap(),
        band_facts
    );

    sim.game.active_player = visitor;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let move_back = c6_sim::Command::MoveUnit {
        unit: foreign_band,
        to: origin,
    };
    let report = sim.execute(visitor, move_back).unwrap();
    assert_eq!(
        report.movement.unwrap().result,
        c6_sim::engine::MovementResult::Stopped
    );
    assert_eq!(sim.game.units.get(foreign_band).unwrap().plot, landing);
    assert!(
        report
            .events
            .iter()
            .all(|event| !event.contains("Rock Band was expelled"))
    );
}
