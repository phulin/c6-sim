use crate::owner_activation::next_activation;
use c6_sim::{
    civilization::CivilizationSelection,
    culture::{self, CityBonusKind, Slot, Work, WorkKind},
    diplomacy::{Alliance, AllianceKind},
    engine::{Command, Simulator},
    government::GovernmentPhase,
    ids::*,
    model::*,
    modifier::{Condition, Effect, Modifier, Target},
    query, religion,
    research::ResearchWork,
    rules::{DistrictAdjacencyRule, DistrictAdjacencySource, ProjectDef, Ruleset},
    setup::{DifficultySettings, GameConfig, GameDifficulty, new_game_with_roster},
    yields::Yields,
};
use std::{num::NonZeroU8, sync::Arc};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const C: PlayerId = PlayerId(2);
const D: PlayerId = PlayerId(3);

fn fixture() -> (Simulator, CityId) {
    let mut rules = Ruleset::stock();
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    rules.improvements.get_mut("mine").unwrap().tourism = 103;
    rules.projects.insert(
        "fixture_project".into(),
        ProjectDef {
            cost: 1_000_000,
            ..Default::default()
        },
    );
    let mut game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 26,
            height: 16,
            major_players: 4,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &vec![
            CivilizationSelection {
                civilization: "rome".into(),
                leader: "trajan".into(),
            };
            4
        ],
    )
    .unwrap();
    for peer in [B, C] {
        let player = game.players.get_mut(peer).unwrap();
        player.civics.insert("early_empire".into());
        player.met.insert(A);
    }
    game.players.get_mut(A).unwrap().met.extend([B, C]);
    let mut sim = Simulator::new(rules.into(), game).unwrap();
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(A, found).unwrap();
    let home = sim.game.players.get(A).unwrap().cities[0];
    sim.execute(
        A,
        Command::SetProduction {
            city: home,
            production: Production::Project("fixture_project".into()),
        },
    )
    .unwrap();
    sim.execute(
        A,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.execute(
        A,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    sim.game.systems.environment.hazards.clear();
    sim.game.turn = 2;
    sim.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(A, B),
        Alliance {
            a: A,
            b: B,
            kind: AllianceKind::Cultural,
            experience: 23_999,
            until: 30,
            boost_elapsed: 0,
        },
    );
    sim.game.diplomacy.relation_mut(A, B).alliance = true;
    (sim, home)
}

fn alliance(game: &mut Game) -> &mut Alliance {
    game.systems
        .diplomacy
        .alliances
        .get_mut(&Diplomacy::key(A, B))
        .unwrap()
}

fn neutral_plot(game: &Game) -> PlotId {
    game.board
        .ids()
        .find(|&id| {
            let plot = game.board.get(id).unwrap();
            plot.owner.is_none() && plot.wonder.is_none() && plot.terrain == Terrain::Grassland
        })
        .unwrap()
}

fn partner_city(game: &mut Game) -> CityId {
    let plot = neutral_plot(game);
    let city = game.cities.insert(City {
        owner: B,
        founder: B,
        plot,
        population: 1,
        loyalty: 100,
        territory: [plot].into(),
        ..City::default()
    });
    let player = game.players.get_mut(B).unwrap();
    player.cities.push(city);
    if player.capital.is_none() {
        player.capital = Some(city);
    }
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.feature = None;
    tile.resource = None;
    tile.owner = Some(B);
    city
}

fn district(game: &mut Game, city: CityId, kind: &str, plot: PlotId) -> DistrictId {
    let id = game.districts.insert(District {
        kind: kind.into(),
        plot,
        city,
        ..District::default()
    });
    let city = game.cities.get_mut(city).unwrap();
    city.districts.push(id);
    city.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(city.owner);
    tile.district = Some(id);
    id
}

fn recurring_culture(sim: &Simulator, actor: PlayerId) -> i32 {
    query::player_recurring_culture(&sim.rules, &sim.game, actor)
}

#[test]
fn both_partners_share_city_culture_through_the_normal_civic_settlement() {
    let (mut sim, a_city) = fixture();
    let b_cities = [partner_city(&mut sim.game), partner_city(&mut sim.game)];
    let rules = Arc::make_mut(&mut sim.rules);
    let square = rules.districts.get_mut("theater_square").unwrap();
    square.base_yields.culture = 110;
    square.adjacency_rules.clear();
    for city in b_cities {
        let plot = neutral_plot(&sim.game);
        district(&mut sim.game, city, "theater_square", plot);
    }
    let donor_religion = sim.game.world.religions.insert(Religion {
        founder: B,
        name: "Fixture".into(),
        beliefs: ["lay_ministry".into()].into(),
        holy_city: Some(b_cities[0]),
    });
    sim.game.players.get_mut(B).unwrap().religion = Some(donor_religion);
    sim.game
        .cities
        .get_mut(b_cities[0])
        .unwrap()
        .religion_followers
        .insert(donor_religion, 1);
    assert_eq!(
        religion::founder_recurring_yields(&sim.rules, &sim.game, B).culture,
        100
    );
    sim.game.world.difficulty = Some(DifficultySettings {
        level: GameDifficulty::Deity,
        human_player: C,
    });
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Player,
            condition: Condition::Always,
            effect: Effect::YieldPercent(Yields {
                culture: 20,
                ..Yields::ZERO
            }),
        });

    let a_local = query::city_yields(&sim.rules, &sim.game, a_city);
    let b_local = b_cities.map(|city| query::city_yields(&sim.rules, &sim.game, city).culture);
    // Palace, monument and population in A's city. B's cities both have a
    // Theater Square and one has a Palace. Deity adds 40% and the city
    // without a Palace loses 10% for Displeased Happiness.
    let a_raw = 1181i64;
    let b_raw = [858i64, 464];
    let b_share = 83 + 45;
    let cents = |raw| (raw * 100 / 256) as i32;
    assert_eq!(a_local.culture, cents(a_raw));
    assert_eq!(b_local, b_raw.map(cents));
    assert_eq!(
        query::recurring_culture_percent(&sim.rules, &sim.game, A),
        20
    );
    assert_eq!(
        query::recurring_culture_percent(&sim.rules, &sim.game, B),
        0
    );
    let before_c = recurring_culture(&sim, C);
    let before_science = query::player_recurring_science(&sim.rules, &sim.game, A);
    let mut level_two = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    alliance(&mut level_two.game).experience = 8_000;
    let baseline_a = a_raw + a_raw * 20 / 100;
    assert_eq!(recurring_culture(&level_two, A), cents(baseline_a));

    alliance(&mut sim.game).experience = 24_000;
    let a_bonus = b_share * 25_600 / baseline_a;
    let expected_a = a_raw + a_raw * (20 * 256 + a_bonus) / 25_600;
    let baseline_b = b_raw.into_iter().sum::<i64>() + 256; // Lay Ministry.
    let b_bonus = (a_raw * 25 / 256) * 25_600 / baseline_b;
    let expected_b = baseline_b + baseline_b * b_bonus / 25_600;
    assert_eq!(recurring_culture(&sim, A), cents(expected_a));
    assert_eq!(recurring_culture(&sim, B), cents(expected_b));
    assert_eq!(recurring_culture(&sim, C), before_c);
    assert_eq!(
        query::player_recurring_science(&sim.rules, &sim.game, A),
        before_science
    );
    assert_eq!(query::city_yields(&sim.rules, &sim.game, a_city), a_local);
    next_activation(&mut sim, A);
    next_activation(&mut level_two, A);
    let a = sim.game.players.get(A).unwrap();
    assert_eq!(a.research.invested_work("pottery").raw_q8(), 896);
    assert_eq!(
        a.civic_research.invested_work("code_of_laws").raw_q8(),
        expected_a
    );
    assert_eq!(
        level_two
            .game
            .players
            .get(A)
            .unwrap()
            .civic_research
            .invested_work("code_of_laws")
            .raw_q8(),
        baseline_a
    );
    assert_eq!(
        sim.game.systems.culture.lifetime_culture[&A].hundredths()
            - level_two.game.systems.culture.lifetime_culture[&A].hundredths(),
        i64::from(cents(expected_a) - cents(baseline_a))
    );
    assert_eq!(
        sim.game.systems.city_economy.cities[&a_city].border_culture,
        level_two.game.systems.city_economy.cities[&a_city].border_culture
    );
}

#[test]
fn stock_alliance_culture_requires_a_nonzero_recipient_rate() {
    let (mut sim, _) = fixture();
    let city = partner_city(&mut sim.game);
    assert!(query::city_yields(&sim.rules, &sim.game, city).culture > 0);
    alliance(&mut sim.game).experience = 24_000;
    let recipient = sim.game.players.get_mut(A).unwrap();
    recipient.cities.clear();
    recipient.capital = None;
    assert_eq!(recurring_culture(&sim, A), 0);
}

#[test]
fn stock_anarchy_spends_research_overflow_without_fresh_city_income() {
    let (mut sim, city) = fixture();
    let normal = query::city_yields(&sim.rules, &sim.game, city);
    assert!(normal.science > 0 && normal.culture > 0);

    let player = sim.game.players.get_mut(A).unwrap();
    player.research.overflow = ResearchWork::from_raw_q8(51);
    player.civic_research.overflow = ResearchWork::from_raw_q8(77);
    player.government_phase = GovernmentPhase::StockAnarchy {
        end_turn: sim.game.turn + 3,
    };
    player.last_government_adoption_turn = Some(sim.game.turn);
    *player
        .government_history
        .get_mut(player.government.as_str())
        .unwrap() = 2;
    assert_eq!(query::player_recurring_science(&sim.rules, &sim.game, A), 0);
    assert_eq!(recurring_culture(&sim, A), 0);

    next_activation(&mut sim, A);
    let player = sim.game.players.get(A).unwrap();
    assert_eq!(player.research.invested_work("pottery").raw_q8(), 51);
    assert_eq!(
        player.civic_research.invested_work("code_of_laws").raw_q8(),
        77
    );
}

#[test]
fn authored_cultural_alliance_shares_the_partner_city_subtotal() {
    let (mut sim, recipient) = fixture();
    let donor_cities = [partner_city(&mut sim.game), partner_city(&mut sim.game)];
    Arc::make_mut(&mut sim.rules).id = "authored-culture-sharing".into();
    sim.game.ruleset_id = sim.rules.id.clone();
    sim.game.world.difficulty = Some(DifficultySettings {
        level: GameDifficulty::Deity,
        human_player: C,
    });
    alliance(&mut sim.game).experience = 24_000;

    let local = query::city_yields(&sim.rules, &sim.game, recipient).culture;
    let donor_culture = donor_cities
        .map(|city| query::city_yields(&sim.rules, &sim.game, city).culture)
        .into_iter()
        .sum::<i32>();
    assert!(donor_culture > 0);
    assert_eq!(
        recurring_culture(&sim, A),
        (local + donor_culture / 10) * 140 / 100
    );
}

fn writing(game: &mut Game, owner: PlayerId, city: CityId) {
    game.systems.culture.works.push(Work {
        kind: WorkKind::Writing,
        era: Era::Ancient,
        name: "Fixture work".into(),
        creator: "fixture_writer".into(),
        origin: owner,
        location: Slot {
            city,
            building: "palace".into(),
            index: 0,
        }
        .into(),
    });
}

fn mine(game: &mut Game, plot: PlotId) {
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(B);
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
}

#[test]
fn tourism_share_uses_current_city_sources_and_recipient_pressure() {
    let (mut sim, a_city) = fixture();
    let b_city = partner_city(&mut sim.game);
    let other_city = partner_city(&mut sim.game);
    for city in [b_city, other_city] {
        let center = sim.game.cities.get(city).unwrap().plot;
        let plot = sim
            .game
            .board
            .ids()
            .find(|&id| {
                sim.game.board.distance(center, id) == Some(3)
                    && sim
                        .game
                        .board
                        .get(id)
                        .is_some_and(|tile| tile.owner.is_none() && tile.wonder.is_none())
            })
            .unwrap();
        mine(&mut sim.game, plot);
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(plot);
    }
    writing(&mut sim.game, A, a_city);
    writing(&mut sim.game, B, b_city);
    let religion = sim.game.world.religions.insert(Religion {
        founder: B,
        name: "Fixture".into(),
        beliefs: Default::default(),
        holy_city: Some(b_city),
    });
    let donor = sim.game.players.get_mut(B).unwrap();
    donor.religion = Some(religion);
    donor
        .technologies
        .extend(["printing".into(), "computers".into()]);
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .civics
        .insert("environmentalism".into());
    sim.game
        .players
        .get_mut(C)
        .unwrap()
        .civics
        .insert("enlightenment".into());
    let player = sim.game.players.get_mut(C).unwrap();
    player.civics.insert("suffrage".into());
    player.government = "democracy".into();
    player.government_history = c6_sim::government::initial_history("democracy");
    player.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&sim.rules, "democracy");
    sim.game
        .systems
        .diplomacy
        .treaties
        .push(c6_sim::diplomacy::Treaty {
            agreement: 0,
            from: B,
            to: A,
            terms: c6_sim::diplomacy::Terms {
                open_borders: true,
                ..Default::default()
            },
            until: sim.game.turn + 10,
        });

    let plot = neutral_plot(&sim.game);
    let neighbor = sim.game.board.neighbors(plot)[0];
    assert!(sim.game.board.set_river(plot, neighbor, true));
    district(&mut sim.game, b_city, "campus", plot);
    let campus = Arc::make_mut(&mut sim.rules)
        .districts
        .get_mut("campus")
        .unwrap();
    campus.adjacency.science = 107;
    campus.adjacency_rules = vec![DistrictAdjacencyRule {
        source: DistrictAdjacencySource::River,
        per: NonZeroU8::MIN,
        percent: 100,
    }];
    sim.game
        .systems
        .culture
        .people_effects
        .cities
        .entry(b_city)
        .or_default()
        .insert(CityBonusKind::AdjacencyTourism, 1);
    let kenzo_tourism = culture::tourism_with_rules(&sim.rules, &sim.game, B)
        - culture::tourism(&sim.rules, &sim.game, B);
    assert_eq!(kenzo_tourism, 133);

    let owned = culture::tourism_sources(&sim.rules, &sim.game, B);
    assert_eq!(owned.secular, (206 + 400) * 125 / 100);
    assert_eq!(owned.religious, 1000);
    let secular = (owned.secular + i64::from(kenzo_tourism)) / 5;
    let religious = owned.religious / 5;
    let own = i64::from(culture::tourism_with_rules(&sim.rules, &sim.game, A));
    assert_eq!(own, 250);

    // An unaffiliated tile generates no source Tourism, and lifetime pressure is not shared.
    let unassigned = neutral_plot(&sim.game);
    mine(&mut sim.game, unassigned);
    culture::accrue_tourism(&mut sim.game, B, C, 12345);
    let donor_before = culture::tourism_with_rules(&sim.rules, &sim.game, B);
    assert_eq!(
        i64::from(donor_before),
        owned.secular + owned.religious + i64::from(kenzo_tourism)
    );
    assert_eq!(
        culture::tourism_to_with_rules(&sim.rules, &sim.game, A, C),
        159
    );

    alliance(&mut sim.game).experience = 24_000;
    let total = (own + secular + religious) as i32;
    assert_eq!(culture::tourism_with_rules(&sim.rules, &sim.game, A), total);
    assert_eq!(
        culture::tourism_with_rules(&sim.rules, &sim.game, B),
        donor_before + (own / 5) as i32
    );
    assert_eq!(culture::tourism_with_rules(&sim.rules, &sim.game, C), 0);
    assert_eq!(
        culture::tourism_sources_in_city(&sim.rules, &sim.game, A, a_city).secular,
        own
    );
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), A);
    assert_eq!(view.culture_work_ids().collect::<Vec<_>>(), [0]);
    assert!(
        view.culture_options(culture::DecisionScope::Work(1))
            .is_empty()
    );
    assert_eq!(view.tourism_per_turn(), total);
    let rankings = view.world_rankings().unwrap();
    assert_eq!(
        rankings.culture_rivals.keys().copied().collect::<Vec<_>>(),
        [B, C]
    );
    assert!(
        rankings
            .culture_rivals
            .values()
            .all(|rival| rival.visiting_tourists_from == 0)
    );

    // The ally contributes 8 nominal nonreligious and 10 nominal religious Tourism.
    // Their shared Q8 output is added separately after each rival coefficient.
    let vs_b = 608;
    let vs_c = 518;
    assert_eq!(
        culture::tourism_to_with_rules(&sim.rules, &sim.game, A, B),
        vs_b
    );
    assert_eq!(culture::tourism_to(&sim.rules, &sim.game, A, C), vs_c);
    next_activation(&mut sim, A);
    let pressure = |rival| culture::tourism_to_with_rules(&sim.rules, &sim.game, A, rival);
    assert!(pressure(B) > pressure(C));
    assert_eq!(
        sim.game.systems.culture.tourism_by_target[&A],
        [(B, pressure(B)), (C, pressure(C))].into()
    );
    assert_eq!(sim.game.systems.culture.tourism_by_target[&B][&C], 12345);
    assert!(!sim.game.players.get(A).unwrap().met.contains(&D));
}

#[test]
fn sharing_follows_ownership_anarchy_war_death_and_expiry() {
    let (mut sim, _) = fixture();
    let b_city = partner_city(&mut sim.game);
    let b_plot = sim.game.cities.get(b_city).unwrap().plot;
    writing(&mut sim.game, B, b_city);
    let normal_culture = recurring_culture(&sim, A);
    alliance(&mut sim.game).experience = 24_000;
    let shared_culture = recurring_culture(&sim, A);
    assert!(shared_culture > normal_culture);
    assert_eq!(culture::tourism(&sim.rules, &sim.game, A), 40);
    sim.game.players.get_mut(C).unwrap().government = "democracy".into();
    // A has no own Tourism. B's 2 Tourism still contributes 102/256 towards C.
    assert_eq!(
        culture::tourism_to_with_rules(&sim.rules, &sim.game, A, C),
        39
    );

    let anarchy = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    sim.game.players.get_mut(A).unwrap().government_phase = anarchy.clone();
    assert_eq!(recurring_culture(&sim, A), 0);
    sim.game.players.get_mut(A).unwrap().government_phase = GovernmentPhase::Stable;
    sim.game.players.get_mut(B).unwrap().government_phase = anarchy;
    assert_eq!(recurring_culture(&sim, A), shared_culture);
    sim.game.players.get_mut(B).unwrap().government_phase = GovernmentPhase::Stable;

    let assert_inactive = |game| {
        let changed = Simulator {
            rules: Arc::clone(&sim.rules),
            game,
        };
        assert_eq!(recurring_culture(&changed, A), normal_culture);
        assert_eq!(culture::tourism(&changed.rules, &changed.game, A), 0);
    };
    let mut expired = sim.game.clone();
    alliance(&mut expired).until = expired.turn;
    assert_inactive(expired);
    let mut war = sim.game.clone();
    war.diplomacy.relation_mut(A, B).at_war = true;
    assert_inactive(war);
    let mut eliminated = sim.game.clone();
    eliminated.players.get_mut(B).unwrap().alive = false;
    assert_inactive(eliminated);
    sim.game.cities.get_mut(b_city).unwrap().owner = C;
    sim.game.board.get_mut(b_plot).unwrap().owner = Some(C);
    assert_inactive(sim.game);
}
