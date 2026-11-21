use c6_sim::{
    city_economy,
    civilization::CivilizationSelection,
    diplomacy,
    engine::{self, GameEvent},
    environment,
    hex::{Board, Hex},
    ids::{CityId, PlayerId, PlotId},
    model::{City, District, Feature, Game, Plot, Production, Terrain, WonderLayout},
    modifier::{
        Condition, Effect, Modifier, Operation, Recipient, RecipientCondition, RecipientKind,
        Target, Value, wonder_modifiers,
    },
    ordinary_content::{self, CityCondition, WonderEffect},
    production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game_with_roster},
    yields::Yields,
};

const OWNER: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);

fn fixture() -> (Ruleset, Game) {
    let rules = Ruleset::stock();
    let config = GameConfig {
        width: 24,
        height: 10,
        major_players: 2,
        city_states: 0,
        barbarians: false,
        tribal_villages: false,
        ..Default::default()
    };
    let rome = CivilizationSelection {
        civilization: "rome".into(),
        leader: "trajan".into(),
    };
    let board = Board::new(config.width, config.height, false, Plot::default());
    let mut game = new_game_with_roster(&rules, config, &[rome.clone(), rome]).unwrap();
    game.board = board;
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.known_cliff_edges.clear();
        player.known_plots.clear();
        player.discovered.clear();
        player.visible.clear();
    }
    (rules, game)
}

fn plot(game: &Game, q: i32, r: i32) -> PlotId {
    game.board.id_at(Hex { q, r }).unwrap()
}

fn city(game: &mut Game, owner: PlayerId, q: i32, r: i32) -> CityId {
    let center = plot(game, q, r);
    let id = game.cities.insert(City {
        owner,
        founder: owner,
        plot: center,
        population: 1,
        loyalty: 100,
        ..Default::default()
    });
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(id);
    player.capital.get_or_insert(id);
    district(game, id, center, "city_center", &[]);
    game.board.get_mut(center).unwrap().city = Some(id);
    id
}

fn claim(game: &mut Game, city: CityId, plot: PlotId) -> &mut Plot {
    let city = game.cities.get_mut(city).unwrap();
    city.territory.insert(plot);
    let plot = game.board.get_mut(plot).unwrap();
    assert!(plot.owner.replace(city.owner).is_none());
    plot
}

fn district(game: &mut Game, city: CityId, plot: PlotId, kind: &str, buildings: &[&str]) {
    let district = game.districts.insert(District {
        city,
        plot,
        kind: kind.into(),
        buildings: buildings.iter().map(|&key| key.into()).collect(),
        ..Default::default()
    });
    claim(game, city, plot).district = Some(district);
    game.cities.get_mut(city).unwrap().districts.push(district);
}

fn select_wonder(rules: &Ruleset, game: &mut Game, city: CityId, kind: &str, plot: PlotId) {
    let wonder = Production::Wonder {
        kind: kind.into(),
        plot,
        layout: WonderLayout::SinglePlot,
    };
    production::select(rules, game, city, wonder).unwrap();
    production::add(rules, game, city, rules.wonders[kind].cost).unwrap();
}

#[test]
fn colossus_adds_host_gold_and_grants_one_trader_on_completion() {
    let (rules, mut game) = fixture();
    let other = city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let rival = city(&mut game, RIVAL, 11, 0);
    game.cities.get_mut(host).unwrap().amenities_bonus = 1;
    let harbor = plot(&game, 10, 3);
    district(&mut game, host, harbor, "harbor", &[]);
    game.board.get_mut(harbor).unwrap().terrain = Terrain::Coast;
    let site = plot(&game, 10, 4);
    claim(&mut game, host, site).terrain = Terrain::Coast;
    let sea = plot(&game, 11, 4);
    game.board.get_mut(sea).unwrap().terrain = Terrain::Ocean;
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());

    select_wonder(&rules, &mut game, host, "colossus", site);
    let cities = [host, other, rival];
    let before = cities.map(|id| query::city_yields(&rules, &game, id));
    let capacity = query::trade_capacity(&rules, &game, OWNER);
    assert_eq!(query::owned_trader_count(&rules, &game, OWNER), 0);
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    let completion = game.flow.pending_events.pop_back().unwrap();
    assert!(
        matches!(&completion, GameEvent::ProductionCompleted { item: Production::Wonder { kind, .. }, .. } if kind == "colossus")
    );
    for (id, original) in cities.into_iter().zip(before) {
        assert_eq!(
            query::city_yields(&rules, &game, id) - original,
            Yields {
                gold: if id == host { 300 } else { 0 },
                ..Yields::ZERO
            }
        );
    }
    assert_eq!(query::trade_capacity(&rules, &game, OWNER), capacity + 1);
    assert_eq!(query::owned_trader_count(&rules, &game, OWNER), 0);

    // The completion event carries the grant and can be delivered again safely.
    for _ in 0..2 {
        ordinary_content::on_event(&rules, &mut game, &completion);
        assert_eq!(query::owned_trader_count(&rules, &game, OWNER), 1);
        assert_eq!(query::owned_trader_count(&rules, &game, RIVAL), 0);
    }
}

fn colosseum_outputs(rules: &Ruleset, game: &Game, city: CityId) -> (i32, i32, i32) {
    (
        query::city_yields(rules, game, city).culture,
        query::amenities(rules, game, city),
        diplomacy::loyalty_change(rules, game, city),
    )
}

#[test]
fn colosseum_uses_the_completed_plot_and_its_current_owner() {
    let (rules, mut game) = fixture();
    let seven = city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let six = city(&mut game, OWNER, 17, 4);
    let rival = city(&mut game, RIVAL, 11, 0);
    let arena = plot(&game, 10, 4);
    district(&mut game, host, arena, "entertainment_complex", &["arena"]);
    let site = plot(&game, 11, 4);
    claim(&mut game, host, site);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .insert("games_and_recreation".into());
    for id in [host, six, rival] {
        let existing = query::amenities(&rules, &game, id);
        game.cities.get_mut(id).unwrap().amenities_bonus -= existing;
    }

    // Relative to the host center, the six-hex recipient is eight away and
    // the seven-hex city is five away. Only the built wonder plot is in range.
    let cities = [host, six, seven, rival];
    let before = cities.map(|id| colosseum_outputs(&rules, &game, id));
    select_wonder(&rules, &mut game, host, "colosseum", site);
    assert_eq!(
        cities.map(|id| colosseum_outputs(&rules, &game, id)),
        before
    );
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));
    let unchanged = serde_json::to_vec(&game).unwrap();
    let [host_y, six_y, seven_y, rival_y] = cities.map(|id| colosseum_outputs(&rules, &game, id));
    assert_eq!(serde_json::to_vec(&game).unwrap(), unchanged);
    assert_eq!(
        host_y,
        (before[0].0 + 200, before[0].1 + 2, before[0].2 + 2)
    );
    assert_eq!(six_y, (before[1].0 + 200, before[1].1 + 2, before[1].2 + 2));
    assert_eq!(seven_y, before[2]);
    assert_eq!(rival_y, before[3]);

    let mut round = game.clone();
    let recipient = round.cities.get_mut(six).unwrap();
    recipient.loyalty = 50;
    recipient.amenities_bonus += 2;
    recipient.modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::FlatYields(Yields {
            culture: 5,
            ..Yields::ZERO
        }),
    });
    // Culture receives the flat bonus, then 10% from happiness and 50% from loyalty.
    // An odd total lets rounding distinguish the order of the two multipliers.
    assert_eq!(
        query::city_yields(&rules, &round, six).culture,
        (six_y.0 + 5) * 110 / 100 * 50 / 100
    );
    let delta = diplomacy::loyalty_breakdown(&rules, &round, six).total();
    diplomacy::on_round(&rules, &mut round);
    assert_eq!(round.cities.get(six).unwrap().loyalty, 50 + delta);

    engine::transfer_city(&rules, &mut game, host, RIVAL).unwrap();
    let former_recipient = colosseum_outputs(&rules, &game, six);
    assert_eq!(
        (former_recipient.0, former_recipient.1),
        (before[1].0, before[1].1)
    );
    let new_recipient = colosseum_outputs(&rules, &game, rival);
    assert_eq!(
        (new_recipient.0, new_recipient.1),
        (rival_y.0 + 200, rival_y.1 + 2)
    );

    game.systems
        .environment
        .hazards
        .entry(site)
        .or_default()
        .lowland = Some(0);
    game.world.co2 = i32::MAX;
    environment::on_round(&rules, &mut game);
    assert!(game.systems.environment.hazards[&site].submerged);
    assert_eq!(
        colosseum_outputs(&rules, &game, rival),
        (
            new_recipient.0 - 200,
            new_recipient.1 - 2,
            new_recipient.2 - 2
        )
    );
}

#[test]
fn petra_adds_yields_only_to_the_host_citys_owned_desert_without_floodplains() {
    let (rules, mut game) = fixture();
    let other = city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let rival = city(&mut game, RIVAL, 11, 0);
    game.cities.get_mut(host).unwrap().amenities_bonus = 1;
    let site = plot(&game, 10, 4);
    claim(&mut game, host, site).terrain = Terrain::Desert;
    let desert = plot(&game, 8, 4);
    claim(&mut game, host, desert).terrain = Terrain::Desert;
    let hills = plot(&game, 8, 5);
    let desert_hills = claim(&mut game, host, hills);
    desert_hills.terrain = Terrain::Desert;
    desert_hills.hills = true;
    let floodplains = plot(&game, 9, 3);
    let floodplain = claim(&mut game, host, floodplains);
    floodplain.terrain = Terrain::Desert;
    floodplain.feature = Some(Feature::Floodplains);
    let grassland = plot(&game, 10, 3);
    claim(&mut game, host, grassland);
    let friendly_desert = plot(&game, 7, 4);
    claim(&mut game, other, friendly_desert).terrain = Terrain::Desert;
    let foreign_desert = plot(&game, 10, 1);
    claim(&mut game, rival, foreign_desert).terrain = Terrain::Desert;
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert("mathematics".into());

    select_wonder(&rules, &mut game, host, "petra", site);
    let command = city_economy::Command::LockTile {
        city: host,
        plot: desert,
        locked: true,
    };
    city_economy::validate(&rules, &game, OWNER, &command).unwrap();
    city_economy::apply(&rules, &mut game, OWNER, command);
    let cases = [
        (host, desert, true),
        (host, hills, true),
        (host, floodplains, false),
        (host, grassland, false),
        (other, friendly_desert, false),
        (rival, foreign_desert, false),
        (host, friendly_desert, false),
        (host, foreign_desert, false),
    ];
    let before = cases.map(|(city, plot, _)| query::worked_plot_yields(&rules, &game, city, plot));
    let before_city = query::city_yields(&rules, &game, host);
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut Vec::new()
    ));

    let petra = Yields {
        food: 200,
        production: 100,
        gold: 200,
        ..Yields::ZERO
    };
    for ((city, plot, eligible), original) in cases.into_iter().zip(before) {
        assert_eq!(
            query::worked_plot_yields(&rules, &game, city, plot) - original,
            if eligible { petra } else { Yields::ZERO },
            "city {city:?}, plot {plot:?}"
        );
    }
    assert_eq!(query::city_yields(&rules, &game, host) - before_city, petra);
}

#[test]
fn stock_local_percent_rules_keep_scope_and_source_attribution() {
    let (rules, mut game) = fixture();
    let host = city(&mut game, OWNER, 9, 4);
    let friendly = city(&mut game, OWNER, 4, 4);
    let rival = city(&mut game, RIVAL, 11, 0);
    let cases = [
        ("broadway", Value::Culture(20)),
        ("kotoku_in", Value::Faith(20)),
        ("oxford_university", Value::Science(20)),
        ("ruhr_valley", Value::Production(20)),
    ];
    for (key, value) in cases {
        let definition = &rules.wonders[key];
        assert!(
            !definition
                .effects
                .iter()
                .any(|effect| matches!(effect, WonderEffect::CityYieldPercent(..)))
        );
        assert_eq!(definition.modifier_rules.len(), 1);
        let rule = &definition.modifier_rules[0];
        assert_eq!(rule.recipient, RecipientKind::City);
        assert_eq!(rule.conditions, [RecipientCondition::SameCity]);
        assert_eq!(rule.operations, [Operation::AddPercent(value)]);
    }
    assert_eq!(
        wonder_modifiers(&rules, &game, Recipient::City(host)).count(),
        0
    );
    // The registry represents completed wonders; a selected order is not a source.
    let site = plot(&game, 10, 4);
    game.cities.get_mut(host).unwrap().production = Some(Production::Wonder {
        kind: "broadway".into(),
        plot: site,
        layout: WonderLayout::SinglePlot,
    });
    assert_eq!(
        wonder_modifiers(&rules, &game, Recipient::City(host)).count(),
        0
    );
    let unaffected = [friendly, rival].map(|id| query::city_yields(&rules, &game, id));
    for (key, _) in cases {
        game.world.wonders.insert(key.into(), host);
    }
    assert_eq!(
        [friendly, rival].map(|id| query::city_yields(&rules, &game, id)),
        unaffected
    );
    let grants: Vec<_> = wonder_modifiers(&rules, &game, Recipient::City(host)).collect();
    assert_eq!(grants.len(), cases.len());
    for (grant, (key, _)) in grants.iter().zip(cases) {
        assert_eq!(
            (grant.wonder, grant.city, grant.rule_index),
            (key, host, Some(0))
        );
        assert_eq!(grant.adjustments.add.yields, Yields::ZERO);
    }
    for recipient in [
        Recipient::City(friendly),
        Recipient::City(rival),
        Recipient::Plot {
            city: host,
            plot: game.cities.get(host).unwrap().plot,
        },
    ] {
        assert_eq!(wonder_modifiers(&rules, &game, recipient).count(), 0);
    }
    // Source ownership changes do not turn a local rule into an empire grant.
    game.cities.get_mut(host).unwrap().owner = RIVAL;
    assert_eq!(
        wonder_modifiers(&rules, &game, Recipient::City(host)).count(),
        4
    );
    assert_eq!(
        wonder_modifiers(&rules, &game, Recipient::City(rival)).count(),
        0
    );
}

#[test]
fn stock_local_percent_rules_stack_before_rounding_and_preserve_legacy_pipeline() {
    let (mut rules, mut game) = fixture();
    city(&mut game, OWNER, 4, 4);
    let host = city(&mut game, OWNER, 9, 4);
    let percent = Yields {
        production: 20,
        science: 20,
        culture: 20,
        faith: 20,
        ..Yields::ZERO
    };
    for key in ["broadway", "kotoku_in", "oxford_university", "ruhr_valley"] {
        game.world.wonders.insert(key.into(), host);
    }
    // Odd hundredths distinguish one additive percentage application from
    // sequential multiplication or rounding each source's bonus separately.
    game.cities.get_mut(host).unwrap().modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::FlatYields(Yields {
            production: 137,
            science: 137,
            culture: 137,
            faith: 137,
            ..Yields::ZERO
        }),
    });
    let mut baseline = rules.clone();
    for key in ["broadway", "kotoku_in", "oxford_university", "ruhr_valley"] {
        baseline
            .wonders
            .get_mut(key)
            .unwrap()
            .modifier_rules
            .clear();
    }
    game.cities.get_mut(host).unwrap().amenities_bonus = 1;
    let base = query::city_yields(&baseline, &game, host);
    assert_eq!(query::amenities(&rules, &game, host), 0);
    game.cities.get_mut(host).unwrap().modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::YieldPercent(Yields {
            production: 13,
            science: 13,
            culture: 13,
            faith: 13,
            ..Yields::ZERO
        }),
    });
    // Custom legacy effects still combine with stock typed rules.
    rules
        .wonders
        .get_mut("broadway")
        .unwrap()
        .effects
        .push(WonderEffect::CityYieldPercent(
            CityCondition::All,
            Yields {
                production: 7,
                science: 7,
                culture: 7,
                faith: 7,
                ..Yields::ZERO
            },
        ));
    let actual = query::city_yields(&rules, &game, host);
    assert_eq!(
        actual,
        Yields {
            production: base.production * 140 / 100,
            science: base.science * 140 / 100,
            culture: base.culture * 140 / 100,
            faith: base.faith * 140 / 100,
            ..base
        }
    );
    let mut legacy = rules.clone();
    for key in ["broadway", "kotoku_in", "oxford_university", "ruhr_valley"] {
        legacy.wonders.get_mut(key).unwrap().modifier_rules.clear();
    }
    legacy
        .wonders
        .get_mut("broadway")
        .unwrap()
        .effects
        .push(WonderEffect::CityYieldPercent(CityCondition::All, percent));
    for (amenities, loyalty) in [(0, 100), (5, 100), (-4, 50), (3, 25)] {
        let state = game.cities.get_mut(host).unwrap();
        state.amenities_bonus = amenities + 1;
        state.loyalty = loyalty;
        assert_eq!(
            query::city_yields(&rules, &game, host),
            query::city_yields(&legacy, &game, host),
            "amenities {amenities}, Loyalty {loyalty}"
        );
        assert_eq!(
            ordinary_content::city_yields(&rules, &game, host),
            ordinary_content::city_yields(&legacy, &game, host)
        );
    }
}
