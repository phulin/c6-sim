//! Synthetic public-reference rules; no original-game parity claim.
use c6_sim::model::DistrictKind;
use c6_sim::{
    Command, MovementPoints, Simulator,
    civilization::{Ability, traits::Trait},
    culture::{self, CityBonusKind, EmpireBonusKind, Slot, Work, WorkKind},
    environment,
    hex::Board,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    trade,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, [CityId; 3]) {
    let r = Ruleset::stock();
    let mut g = new_game(
        &r,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.board = Board::new(12, 12, false, Plot::default());
    g.systems.geography = Default::default();
    let mut cities = Vec::new();
    for actor in [PlayerId(0), PlayerId(1), PlayerId(2)] {
        let plot = PlotId(65 + actor.0 * 15);
        let city = g.cities.insert(City {
            owner: actor,
            founder: actor,
            plot,
            population: 3,
            territory: [plot].into(),
            loyalty: 100,
            production: Some(Production::Unit("scout".into())),
            ..Default::default()
        });
        let p = g.players.get_mut(actor).unwrap();
        p.civilization = "rome".into();
        p.leader = if actor == PlayerId(0) {
            "tokugawa"
        } else {
            "trajan"
        }
        .into();
        p.cities = vec![city];
        p.capital = Some(city);
        p.met = [PlayerId(0), PlayerId(1), PlayerId(2)].into();
        p.known_cliff_edges.clear();
        p.civics.insert("early_empire".into());
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
        g.board.get_mut(plot).unwrap().owner = Some(actor);
        g.board.get_mut(plot).unwrap().city = Some(city);
        cities.push(city);
    }
    (r, g, cities.try_into().unwrap())
}
fn district(g: &mut Game, city: CityId, plot: PlotId, kind: DistrictKind, buildings: &[&str]) {
    let d = g.districts.insert(District {
        city,
        plot,
        kind,
        fortification: matches!(
            kind,
            DistrictKind::Encampment
                | DistrictKind::Ikanda
                | DistrictKind::Thanh
                | DistrictKind::Oppidum
        )
        .then(Default::default),
        buildings: buildings.iter().map(|s| (*s).into()).collect(),
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(d);
    g.cities.get_mut(city).unwrap().territory.insert(plot);
    let t = g.board.get_mut(plot).unwrap();
    t.owner = Some(PlayerId(0));
    t.district = Some(d);
}
fn route(
    r: &Ruleset,
    g: &mut Game,
    owner: PlayerId,
    origin: CityId,
    destination: CityId,
) -> TradeRouteId {
    let trader = g.units.insert(Unit {
        owner,
        kind: "trader".into(),
        plot: g.cities.get(origin).unwrap().plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    let player = g.players.get_mut(owner).unwrap();
    player.units.push(trader);
    player.discovered.extend(g.board.ids());
    trade::apply(
        r,
        g,
        owner,
        trade::Command::Establish {
            trader,
            destination,
        },
    );
    trade::unit_route(g, trader).unwrap()
}
fn writing(g: &mut Game, city: CityId) {
    district(
        g,
        city,
        PlotId(64),
        DistrictKind::TheaterSquare,
        &["amphitheater"],
    );
    g.systems.culture.works.push(Work {
        name: "Synthetic writing".into(),
        creator: "test".into(),
        kind: WorkKind::Writing,
        era: Era::Ancient,
        origin: PlayerId(0),
        location: Slot {
            city,
            building: "amphitheater".into(),
            index: 0,
        }
        .into(),
    });
}
fn pressure(r: &Ruleset, g: &Game, target: u32) -> i64 {
    culture::tourism_to_with_rules(r, g, PlayerId(0), PlayerId(target))
}

fn grant_open_borders(game: &mut Game) {
    game.systems
        .diplomacy
        .treaties
        .push(c6_sim::diplomacy::Treaty {
            agreement: 0,
            from: PlayerId(1),
            to: PlayerId(0),
            terms: c6_sim::diplomacy::Terms {
                open_borders: true,
                ..Default::default()
            },
            until: game.turn + 1,
        });
}

#[test]
fn bakuhan_cancels_the_ordinary_bonus_from_a_trade_partner() {
    let (r, mut g, [a, b, c]) = fixture();
    writing(&mut g, a);
    assert_eq!(culture::tourism(&r, &g, PlayerId(0)), 200);
    assert_eq!((pressure(&r, &g, 1), pressure(&r, &g, 2)), (200, 200));
    let outgoing = route(&r, &mut g, PlayerId(0), a, b);
    assert_eq!((pressure(&r, &g, 1), pressure(&r, &g, 2)), (200, 200));
    g.players.get_mut(PlayerId(0)).unwrap().leader = "trajan".into();
    assert_eq!((pressure(&r, &g, 1), pressure(&r, &g, 2)), (250, 200));
    g.players.get_mut(PlayerId(0)).unwrap().leader = "tokugawa".into();
    trade::cancel(&mut g, outgoing);
    route(&r, &mut g, PlayerId(1), b, a);
    route(&r, &mut g, PlayerId(2), c, b);
    assert_eq!((pressure(&r, &g, 1), pressure(&r, &g, 2)), (200, 200));
}

#[test]
fn stock_trade_tourism_and_its_bonuses_apply_once_in_either_direction() {
    let (mut r, mut g, [a, b, c]) = fixture();
    writing(&mut g, a);
    g.world.wonders.insert("pyramids".into(), b);
    let actor = g.players.get_mut(PlayerId(0)).unwrap();
    actor.leader = "trajan".into();
    actor.government = "merchant_republic".into();
    actor.civics.insert("social_media".into());
    actor.policies.insert("online_communities".into());
    r.policies.insert(
        "authored_trade_tourism".into(),
        r.policies["online_communities"].clone(),
    );
    actor.policies.insert("authored_trade_tourism".into());
    g.systems
        .culture
        .people_effects
        .empire
        .entry(PlayerId(0))
        .or_default()
        .insert(EmpireBonusKind::TradeTourism, 50);

    let incoming = route(&r, &mut g, PlayerId(1), b, a);
    route(&r, &mut g, PlayerId(2), c, b);
    assert_eq!((pressure(&r, &g, 1), pressure(&r, &g, 2)), (450, 200));
    assert_eq!(culture::tourism_to(&r, &g, PlayerId(1), PlayerId(0)), 250);

    let mut authored_rules = r.clone();
    authored_rules.id = "authored-trade-tourism".into();
    assert_eq!(pressure(&authored_rules, &g, 1), 250);

    let outgoing = route(&r, &mut g, PlayerId(0), a, b);
    assert_eq!(pressure(&r, &g, 1), 550);
    let trader = g.trade_routes.get(outgoing).unwrap().trader;
    g.units.get_mut(trader).unwrap().hp = 0;
    assert_eq!(pressure(&r, &g, 1), 450);
    g.units.get_mut(trader).unwrap().hp = 100;
    trade::cancel(&mut g, incoming);
    assert_eq!(pressure(&r, &g, 1), 550);
    assert_eq!(culture::tourism_to(&r, &g, PlayerId(1), PlayerId(0)), 250);
    trade::cancel(&mut g, outgoing);
    assert_eq!(pressure(&r, &g, 1), 200);
    assert_eq!(culture::tourism_to(&r, &g, PlayerId(1), PlayerId(0)), 200);
}

#[test]
fn ordinary_trade_tourism_requires_an_operating_route() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};

    let (r, mut g, [a, b, _]) = fixture();
    writing(&mut g, a);
    g.players.get_mut(PlayerId(0)).unwrap().leader = "trajan".into();
    let incoming = route(&r, &mut g, PlayerId(1), b, a);
    let trader = g.trade_routes.get(incoming).unwrap().trader;
    assert_eq!(pressure(&r, &g, 1), 250);

    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    assert_eq!(pressure(&r, &g, 1), 200);
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = false;
    g.systems.congress.active.push(Enactment {
        resolution: Resolution::TradePolicy,
        side: Side::B,
        target: Target::Player(PlayerId(0)),
        expires: g.turn + 1,
    });
    assert_eq!(pressure(&r, &g, 1), 200);
    g.turn += 1;
    assert_eq!(pressure(&r, &g, 1), 250);

    g.units.get_mut(trader).unwrap().hp = 0;
    assert_eq!(pressure(&r, &g, 1), 200);
    g.units.remove(trader).unwrap();
    assert_eq!(pressure(&r, &g, 1), 200);
    assert!(g.trade_routes.contains(incoming));
}

#[test]
fn installed_trait_controls_identity_without_name_fallback() {
    let (mut r, mut g, [a, b, _]) = fixture();
    writing(&mut g, a);
    route(&r, &mut g, PlayerId(0), a, b);
    // Tokugawa is already leading Rome; leader effect is independent of Japan.
    assert_eq!(pressure(&r, &g, 1), 200);
    r.leaders
        .get_mut("tokugawa")
        .unwrap()
        .abilities
        .retain(|ability| !matches!(ability, Ability::Rule(Trait::Bakuhan)));
    assert_eq!(pressure(&r, &g, 1), 250);
    r.leaders.remove("tokugawa");
    assert_eq!(pressure(&r, &g, 1), 250);
    r.leaders
        .get_mut("trajan")
        .unwrap()
        .abilities
        .push(Ability::Rule(Trait::Bakuhan));
    g.players.get_mut(PlayerId(0)).unwrap().leader = "trajan".into();
    assert_eq!(pressure(&r, &g, 1), 200);
}
#[test]
fn stacks_with_government_merchant_policy_and_open_borders_once() {
    let (r, mut g, [a, b, _]) = fixture();
    writing(&mut g, a);
    route(&r, &mut g, PlayerId(0), a, b);
    grant_open_borders(&mut g);
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.technologies.insert("computers".into());
    p.civics.insert("environmentalism".into());
    p.government = "synthetic_technocracy".into();
    p.civics.insert("social_media".into());
    p.policies.insert("online_communities".into());
    g.players.get_mut(PlayerId(1)).unwrap().government = "synthetic_technocracy".into();
    g.systems
        .culture
        .people_effects
        .empire
        .entry(PlayerId(0))
        .or_default()
        .insert(EmpireBonusKind::TradeTourism, 50);
    // 200 * (100 -10 government +25 Computers +25 Environmentalism)% =280.
    // Rival factor 100 +25 borders +50 merchants +50 policy =225%.
    assert_eq!(culture::tourism(&r, &g, PlayerId(0)), 280);
    assert_eq!(pressure(&r, &g, 1), 450);
    g.players.get_mut(PlayerId(0)).unwrap().leader = "trajan".into();
    assert_eq!(pressure(&r, &g, 1), 500);
    // Rival government penalty remains independent of the route clause.
    g.players.get_mut(PlayerId(1)).unwrap().government = "communism".into();
    g.players.get_mut(PlayerId(0)).unwrap().leader = "tokugawa".into();
    assert_eq!(pressure(&r, &g, 1), 369); // 2 nominal Tourism × 185% in Q8.
}
#[test]
fn normal_sources_and_kenzo_share_the_same_route_modifier() {
    let (r, mut g, [a, b, _]) = fixture();
    writing(&mut g, a);
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.technologies.insert("flight".into());
    p.capital = None; // Isolate route effects from the separately tested district source.
    p.civics.insert("conservation".into());
    district(&mut g, a, PlotId(66), DistrictKind::Thanh, &[]);
    let center = g.cities.get(a).unwrap().plot;
    district(
        &mut g,
        a,
        center,
        DistrictKind::CityCenter,
        &["ancient_walls"],
    );
    g.world.wonders.insert("oracle".into(), a);
    g.world.religions.insert(Religion {
        founder: PlayerId(0),
        name: "Synthetic faith".into(),
        beliefs: Default::default(),
        holy_city: Some(a),
    });
    g.systems
        .culture
        .people_effects
        .cities
        .entry(a)
        .or_default()
        .insert(CityBonusKind::AdjacencyTourism, 1);
    route(&r, &mut g, PlayerId(0), a, b);
    let sources = culture::tourism_sources(&r, &g, PlayerId(0));
    assert!(sources.secular > 200);
    assert_eq!(sources.religious, 800);
    let ordinary = culture::tourism_to(&r, &g, PlayerId(0), PlayerId(1));
    let full = pressure(&r, &g, 1);
    assert!(full > ordinary, "Kenzo's source must be exercised");
    assert_eq!(
        full,
        i64::from(culture::tourism_with_rules(&r, &g, PlayerId(0)))
    );
    g.players.get_mut(PlayerId(0)).unwrap().leader = "trajan".into();
    assert_eq!(
        culture::tourism_to(&r, &g, PlayerId(0), PlayerId(1)),
        ordinary * 125 / 100
    );
    // The route adjustment applies once to the combined recurring sources.
    assert_eq!(pressure(&r, &g, 1), full * 125 / 100);
}
#[test]
fn converted_improvement_and_power_tourism_reach_route_settlement() {
    let (mut r, mut g, [a, b, _]) = fixture();
    let plot = PlotId(64);
    g.cities.get_mut(a).unwrap().territory.insert(plot);
    let t = g.board.get_mut(plot).unwrap();
    t.owner = Some(PlayerId(0));
    t.improvement = Some(Improvement {
        kind: "alcazar".into(),
        pillaged: false,
    });
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("flight".into());
    route(&r, &mut g, PlayerId(0), a, b);
    let converted = pressure(&r, &g, 1);
    assert!(converted > 0);
    r.improvements
        .get_mut("alcazar")
        .unwrap()
        .flight_tourism_source = None;
    assert!(pressure(&r, &g, 1) < converted);
    // Solar generation converts through Biosphere's installed capability.
    g.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .kind = "solar_farm".into();
    g.world.wonders.insert("biosphere".into(), a);
    assert!(environment::renewable_power_tourism(&r, &g, a) > 0);
    let with_power = pressure(&r, &g, 1);
    r.wonders.get_mut("biosphere").unwrap().effects.retain(|e| {
        !matches!(
            e,
            c6_sim::ordinary_content::WonderEffect::RenewablePowerTourism
        )
    });
    let power_delta = with_power - pressure(&r, &g, 1);
    assert!(power_delta > 0);
    g.players.get_mut(PlayerId(0)).unwrap().leader = "trajan".into();
    let without = pressure(&r, &g, 1);
    r.wonders
        .get_mut("biosphere")
        .unwrap()
        .effects
        .push(c6_sim::ordinary_content::WonderEffect::RenewablePowerTourism);
    assert_eq!(pressure(&r, &g, 1) - without, power_delta * 125 / 100);
}
#[test]
fn pure_queries_snapshots_and_actual_culture_turn_accrual_preserve_ledgers() {
    let (r, mut g, [a, b, _]) = fixture();
    writing(&mut g, a);
    route(&r, &mut g, PlayerId(0), a, b);
    culture::record_culture(&mut g, PlayerId(1), 100_000);
    let threshold = culture::tourist_threshold(&g);
    culture::accrue_tourism(&mut g, PlayerId(0), PlayerId(1), threshold - 220);
    let original = serde_json::to_string(&g).unwrap();
    let expected = pressure(&r, &g, 1);
    culture::tourism_sources_in_city(&r, &g, PlayerId(0), a);
    assert_eq!(serde_json::to_string(&g).unwrap(), original); // Includes all RNG streams.
    let mut restored: Game = serde_json::from_str(&original).unwrap();
    culture::on_player_turn(&r, &mut restored, PlayerId(0));
    assert_eq!(
        restored.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(1)],
        threshold - 220 + expected
    );
    assert_eq!(
        restored.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(2)],
        200
    );
    assert_eq!(culture::visiting_tourists(&restored, PlayerId(0)), 0);
    assert_eq!(culture::domestic_tourists(&restored, PlayerId(1)), 10);
    g.players.get_mut(PlayerId(0)).unwrap().leader = "trajan".into();
    culture::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(culture::visiting_tourists(&g, PlayerId(0)), 1);
}
#[test]
fn activation_uses_rules_aware_tourism_and_direct_bursts_remain_unscaled() {
    let r = Arc::new(Ruleset::stock());
    let g = new_game(
        &r,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = Simulator::new(r, g).unwrap();
    let p = s.game.players.get_mut(PlayerId(0)).unwrap();
    p.civilization = "japan".into();
    p.leader = "tokugawa".into();
    p.met.extend([PlayerId(1), PlayerId(2)]);
    p.research.selected = Some("pottery".into());
    p.civic_research.selected = Some("code_of_laws".into());
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .civics
        .insert("early_empire".into());
    let found = s
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    s.execute(PlayerId(0), found).unwrap();
    let a = s.game.players.get(PlayerId(0)).unwrap().cities[0];
    writing(&mut s.game, a);
    s.execute(
        PlayerId(0),
        Command::SetProduction {
            city: a,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    // No-route Tokugawa retains normal output; Flight adds one point per
    // operational City Center and Theater Square during activation.
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("flight".into());
    let expected = pressure(&s.rules, &s.game, 1);
    assert_eq!(expected, 400);
    let snapshot = s.snapshot_json().unwrap();
    let rng = s.game.rng.clone();
    culture::tourism_sources_in_city(&s.rules, &s.game, PlayerId(0), a);
    assert_eq!(s.snapshot_json().unwrap(), snapshot);
    let mut replay = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(replay.game.rng, rng);
    crate::owner_activation::next_activation(&mut s, PlayerId(0));
    crate::owner_activation::next_activation(&mut replay, PlayerId(0));
    assert_eq!(s.snapshot_json().unwrap(), replay.snapshot_json().unwrap());
    assert_eq!(
        s.game.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(1)],
        expected
    );
    let before = s.game.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(1)];
    // Concerts and Court Festival already grant direct target pressure. The generic
    // ledger must continue to accept those explicit amounts without route scaling.
    culture::accrue_tourism(&mut s.game, PlayerId(0), PlayerId(1), 12345);
    assert_eq!(
        s.game.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(1)],
        before + 12345
    );
}

#[test]
fn concert_and_magnificence_callback_bursts_keep_explicit_pressure() {
    use c6_sim::rock_bands::{self, Band};
    let (r, mut g, [a, b, _]) = fixture();
    route(&r, &mut g, PlayerId(0), a, b);
    let venue = g
        .board
        .neighbors(g.cities.get(b).unwrap().plot)
        .into_iter()
        .find(|&plot| {
            let tile = g.board.get(plot).unwrap();
            tile.city.is_none() && tile.district.is_none() && tile.wonder.is_none()
        })
        .unwrap();
    let plot = g.board.get_mut(venue).unwrap();
    plot.owner = Some(PlayerId(1));
    plot.wonder = Some("oracle".into());
    g.cities.get_mut(b).unwrap().territory.insert(venue);
    g.world.wonders.insert("oracle".into(), b);
    let unit = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: "rock_band".into(),
        plot: venue,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        ..Default::default()
    });
    g.systems.culture.rock_bands.bands.insert(
        unit,
        Band {
            owner: PlayerId(0),
            name: "Synthetic Band".into(),
            level: 1,
            album_sales: 0,
            promotions: Default::default(),
            offered: vec![],
            performed: Default::default(),
        },
    );
    let [performer, host, other] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    let threshold = culture::tourist_threshold(&g);
    for target in [host, other] {
        culture::record_culture(&mut g, target, 10_000);
        culture::accrue_tourism(&mut g, performer, target, threshold - 1);
    }
    let mut control = g.clone();
    control.players.get_mut(PlayerId(0)).unwrap().leader = "trajan".into();
    let concert = rock_bands::Command::Concert { unit };
    rock_bands::validate(&r, &g, PlayerId(0), &concert).unwrap();
    rock_bands::validate(&r, &control, PlayerId(0), &concert).unwrap();
    rock_bands::apply(&r, &mut g, PlayerId(0), concert.clone());
    rock_bands::apply(&r, &mut control, PlayerId(0), concert);
    let amount = g.systems.culture.rock_bands.concerts[0].tourism;
    assert!(amount > 0);
    assert_eq!(
        g.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(1)],
        threshold - 1 + amount
    );
    assert_eq!(culture::visiting_tourists(&g, performer), 1);
    assert!(!culture::culturally_dominates(&g, performer, host));
    assert_eq!(
        g.systems.culture.tourism_by_target,
        control.systems.culture.tourism_by_target
    );
    assert_eq!(g.rng, control.rng);
    // Test the existing project completion callback with one duplicate luxury.
    // The callback is identity-agnostic; the project availability validator owns
    // Magnificence eligibility. Custom installed combinations retain that contract.
    let center = g.cities.get(a).unwrap().plot;
    g.board.get_mut(center).unwrap().resource = Some("silk".into());
    district(&mut g, a, PlotId(64), DistrictKind::TheaterSquare, &[]);
    g.board.get_mut(PlotId(64)).unwrap().resource = Some("silk".into());
    let before = g.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(1)];
    c6_sim::civilization::complete::project_completed(&r, &mut g, PlayerId(0), a, "court_festival");
    assert_eq!(
        g.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(1)],
        before + 5000
    );
    assert_eq!(
        g.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(2)],
        threshold - 1 + 5000
    );
    assert_eq!(culture::visiting_tourists(&g, performer), 2);
    assert!(!culture::culturally_dominates(&g, performer, other));
}

#[test]
fn existing_domestic_yields_international_penalty_and_capital_loyalty_remain() {
    use c6_sim::civilization::complete;
    let (r, mut g, [a, b, _]) = fixture();
    district(&mut g, a, PlotId(64), DistrictKind::Campus, &[]);
    let bonus = complete::trade_yields(&r, &g, a, a);
    assert_eq!((bonus.gold, bonus.culture, bonus.science), (200, 100, 100));
    assert_eq!(complete::trade_percent(&r, &g, a, a), 100);
    assert_eq!(complete::trade_percent(&r, &g, a, b), 75);
    assert!(complete::guaranteed_loyalty(&r, &g, a));
}

/// Empty-source cities at exact hex distances; the near city was founded by a
/// rival to exercise the current-ownership rather than founder rule.
fn district_fixture() -> (Ruleset, Game, [CityId; 4]) {
    let (r, mut g, [capital, rival, other]) = fixture();
    g.board = Board::new(24, 18, false, Plot::default());
    for (id, plot) in [
        (capital, PlotId(194)),
        (rival, PlotId(220)),
        (other, PlotId(300)),
    ] {
        g.cities.get_mut(id).unwrap().plot = plot;
        g.cities.get_mut(id).unwrap().territory = [plot].into();
        g.board.get_mut(plot).unwrap().city = Some(id);
        g.board.get_mut(plot).unwrap().owner = Some(g.cities.get(id).unwrap().owner);
    }
    let mut added = Vec::new();
    for plot in [PlotId(200), PlotId(201)] {
        let city = g.cities.insert(City {
            owner: PlayerId(0),
            founder: PlayerId(1),
            plot,
            territory: [plot].into(),
            population: 3,
            ..Default::default()
        });
        g.players.get_mut(PlayerId(0)).unwrap().cities.push(city);
        g.board.get_mut(plot).unwrap().city = Some(city);
        g.board.get_mut(plot).unwrap().owner = Some(PlayerId(0));
        added.push(city);
    }
    assert_eq!(g.board.distance(PlotId(194), PlotId(200)), Some(6));
    assert_eq!(g.board.distance(PlotId(194), PlotId(201)), Some(7));
    district(&mut g, capital, PlotId(194), DistrictKind::CityCenter, &[]);
    district(&mut g, added[0], PlotId(200), DistrictKind::CityCenter, &[]);
    district(&mut g, added[0], PlotId(202), DistrictKind::Campus, &[]); // Plot outside six; city inside.
    district(&mut g, added[0], PlotId(199), DistrictKind::Aqueduct, &[]);
    district(&mut g, added[1], PlotId(198), DistrictKind::Aqueduct, &[]); // Plot inside six; city outside.
    (r, g, [capital, added[0], added[1], rival])
}
fn secular(r: &Ruleset, g: &Game) -> i64 {
    culture::tourism_sources(r, g, PlayerId(0)).secular
}
#[test]
fn flight_district_source_counts_all_classes_at_city_radius_six_only() {
    let (r, mut g, [capital, near, far, _]) = district_fixture();
    assert_eq!(secular(&r, &g), 0);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("flight".into());
    assert_eq!(secular(&r, &g), 400); // Capital center; near center, specialty, non-specialty.
    assert_eq!(
        culture::tourism_sources_in_city(&r, &g, PlayerId(0), capital).secular,
        100
    );
    assert_eq!(
        culture::tourism_sources_in_city(&r, &g, PlayerId(0), near).secular,
        300
    );
    assert_eq!(
        culture::tourism_sources_in_city(&r, &g, PlayerId(0), far).secular,
        0
    );
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .remove("flight");
    assert_eq!(secular(&r, &g), 0);
}
#[test]
fn district_source_tracks_completion_pillage_rules_trait_and_current_ownership() {
    use c6_sim::production::ConstructionStatus;
    let (mut r, mut g, [_, near, _, _]) = district_fixture();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("flight".into());
    let campus = g
        .districts
        .iter()
        .find(|(_, d)| d.city == near && d.kind == DistrictKind::Campus)
        .unwrap()
        .0;
    g.districts.get_mut(campus).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(secular(&r, &g), 300);
    g.districts.get_mut(campus).unwrap().construction = ConstructionStatus::Complete;
    g.districts.get_mut(campus).unwrap().pillaged = true;
    assert_eq!(secular(&r, &g), 300);
    g.districts.get_mut(campus).unwrap().pillaged = false;
    assert_eq!(secular(&r, &g), 400);
    let definition = r.districts.remove(DistrictKind::Campus).unwrap();
    assert_eq!(secular(&r, &g), 300);
    r.districts.insert(DistrictKind::Campus, definition);
    // Captured-city founder identity is irrelevant, but current ownership matters.
    g.cities.get_mut(near).unwrap().owner = PlayerId(1);
    assert_eq!(secular(&r, &g), 100);
    g.cities.get_mut(near).unwrap().owner = PlayerId(0);
    assert_eq!(secular(&r, &g), 400);
    r.leaders.get_mut("tokugawa").unwrap().abilities.clear();
    assert_eq!(secular(&r, &g), 0);
    r.leaders
        .get_mut("trajan")
        .unwrap()
        .abilities
        .push(Ability::Rule(Trait::Bakuhan));
    g.players.get_mut(PlayerId(0)).unwrap().leader = "trajan".into();
    assert_eq!(secular(&r, &g), 400); // Actual trait on Rome/Trajan; no name fallback.
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .cities
        .retain(|id| *id != near);
    g.cities.remove(near);
    assert_eq!(secular(&r, &g), 100); // Orphaned districts contribute no source.
}
#[test]
fn district_source_uses_current_owned_capital_and_recomputes_after_relocation() {
    let (r, mut g, [capital, _, far, _]) = district_fixture();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("flight".into());
    assert_eq!(secular(&r, &g), 400);
    g.players.get_mut(PlayerId(0)).unwrap().capital = Some(far);
    assert_eq!(secular(&r, &g), 400); // Old center at7 drops; far city's aqueduct activates.
    // Distinguish relocation even when the total happens to remain equal.
    assert_eq!(
        culture::tourism_sources_in_city(&r, &g, PlayerId(0), capital).secular,
        0
    );
    assert_eq!(
        culture::tourism_sources_in_city(&r, &g, PlayerId(0), far).secular,
        100
    );
    g.cities.get_mut(far).unwrap().owner = PlayerId(1); // Stale captured-capital pointer.
    assert_eq!(secular(&r, &g), 0);
    g.players.get_mut(PlayerId(0)).unwrap().capital = Some(capital);
    assert_eq!(secular(&r, &g), 400);
    g.players.get_mut(PlayerId(0)).unwrap().capital = None;
    assert_eq!(secular(&r, &g), 0);
    g.players.get_mut(PlayerId(0)).unwrap().capital = Some(CityId(999));
    assert_eq!(secular(&r, &g), 0);
}
#[test]
fn district_tourism_shares_global_rival_film_studio_and_turn_snapshot_paths() {
    let (r, mut g, [_, near, _, rival]) = district_fixture();
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.technologies.extend(["flight".into(), "computers".into()]);
    p.civics.insert("environmentalism".into());
    p.government = "synthetic_technocracy".into();
    g.players.get_mut(PlayerId(1)).unwrap().government = "synthetic_technocracy".into();
    route(&r, &mut g, PlayerId(0), near, rival);
    assert_eq!(secular(&r, &g), 560); // 400 *140% global.
    assert_eq!(pressure(&r, &g, 1), 500); // The cities provide 4 and 1 nominal Tourism.
    grant_open_borders(&mut g);
    assert_eq!(pressure(&r, &g, 1), 625);
    let district = g.cities.get(near).unwrap().districts[0];
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("film_studio".into());
    g.players.get_mut(PlayerId(1)).unwrap().era = Era::Modern;
    assert_eq!(pressure(&r, &g, 1), 1125); // (4 with Film Studio doubled + 1) × 125%.
    let serialized = serde_json::to_string(&g).unwrap();
    let expected = pressure(&r, &g, 1);
    culture::tourism_sources_in_city(&r, &g, PlayerId(0), near);
    assert_eq!(serde_json::to_string(&g).unwrap(), serialized); // RNG and state purity.
    let mut restored: Game = serde_json::from_str(&serialized).unwrap();
    culture::record_culture(&mut restored, PlayerId(1), 10000);
    let threshold = culture::tourist_threshold(&restored);
    culture::accrue_tourism(
        &mut restored,
        PlayerId(0),
        PlayerId(1),
        threshold - expected,
    );
    culture::on_player_turn(&r, &mut restored, PlayerId(0));
    assert_eq!(
        restored.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(1)],
        threshold
    );
    assert_eq!(culture::visiting_tourists(&restored, PlayerId(0)), 1);
    assert_eq!(secular(&r, &restored), 560);
}
