use super::city_state_opening::found_city_state_capital;
use c6_sim::city_economy::FoodBank;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    content::stock_ruleset,
    diplomacy::{self as d, CityStateIdentity, Command, GovernorKind, Promotion},
    engine::{self, Simulator},
    ids::*,
    model::*,
    production::ConstructionStatus,
    setup::{GameConfig, new_game},
};
fn fixture() -> (c6_sim::rules::Ruleset, Game, CityId) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    for a in [PlayerId(0), PlayerId(1), PlayerId(2)] {
        for b in [PlayerId(0), PlayerId(1), PlayerId(2)] {
            if a != b {
                g.players.get_mut(a).unwrap().met.insert(b);
            }
        }
    }
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    found_city_state_capital(&mut sim, PlayerId(2));
    let c = add_city(&mut sim.game, PlayerId(0), PlotId(0), 5);
    (std::sync::Arc::unwrap_or_clone(sim.rules), sim.game, c)
}

fn free_cities(game: &Game) -> PlayerId {
    game.players
        .iter()
        .find_map(|(id, p)| (p.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap()
}

fn add_city(g: &mut Game, owner: PlayerId, plot: PlotId, population: u32) -> CityId {
    let c = g.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population,
        loyalty: 100,
        territory: [plot].into(),
        ..City::default()
    });
    g.players.get_mut(owner).unwrap().cities.push(c);
    g.board.get_mut(plot).unwrap().city = Some(c);
    g.board.get_mut(plot).unwrap().owner = Some(owner);
    c
}
#[test]
fn anshan_grants_science_to_the_city_displaying_writing_relics_and_artifacts() {
    use c6_sim::culture::{Slot, Work, WorkKind, WorkLocation};

    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            city_state_pool: Some(vec!["anshan".into()]),
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let owner = PlayerId(0);
    let city = add_city(&mut game, owner, PlotId(0), 1);
    game.cities.get_mut(city).unwrap().amenities_bonus = 1;
    for (kind, building) in [
        (WorkKind::Writing, BuildingKind::Amphitheater),
        (WorkKind::Relic, BuildingKind::Temple),
        (WorkKind::Artifact, BuildingKind::ArchaeologicalMuseum),
        (WorkKind::Music, BuildingKind::BroadcastCenter),
    ] {
        game.systems.culture.works.push(Work {
            name: format!("{kind:?}"),
            creator: String::new(),
            kind,
            era: Era::Ancient,
            origin: owner,
            location: Slot {
                city,
                owner: building.into(),
                index: 0,
            }
            .into(),
        });
    }
    game.systems.culture.works.push(Work {
        name: "Writing in reserve".into(),
        creator: String::new(),
        kind: WorkKind::Writing,
        era: Era::Ancient,
        origin: owner,
        location: WorkLocation::Reserve { owner },
    });
    let science = |game: &Game| c6_sim::query::city_yields(&rules, game, city).science;
    let baseline = science(&game);
    let (&anshan, _) = game
        .systems
        .diplomacy
        .city_states
        .first_key_value()
        .unwrap();
    game.players
        .get_mut(owner)
        .unwrap()
        .envoys
        .insert(anshan, 3);
    assert_eq!(science(&game) - baseline, 400);
}

#[test]
fn every_governor_tree_is_reachable_and_rejects_unowned_titles() {
    for kind in GovernorKind::ALL {
        let (r, mut g, c) = fixture();
        g.players.get_mut(PlayerId(0)).unwrap().governor_titles = 20;
        if kind == GovernorKind::Ibrahim {
            g.players.get_mut(PlayerId(0)).unwrap().leader = Some(LeaderKind::Suleiman);
        }
        d::apply(
            &r,
            &mut g,
            PlayerId(0),
            Command::AppointGovernor { kind, city: c },
        );
        let mut remaining: Vec<_> = Promotion::ALL
            .into_iter()
            .filter(|p| p.kind() == kind)
            .collect();
        assert_eq!(remaining.len(), 5);
        while !remaining.is_empty() {
            let i = remaining
                .iter()
                .position(|&p| {
                    d::validate(
                        &r,
                        &g,
                        PlayerId(0),
                        &Command::PromoteGovernor { kind, promotion: p },
                    )
                    .is_ok()
                })
                .expect("promotion tree must be connected");
            let p = remaining.remove(i);
            d::apply(
                &r,
                &mut g,
                PlayerId(0),
                Command::PromoteGovernor { kind, promotion: p },
            );
            assert!(
                d::validate(
                    &r,
                    &g,
                    PlayerId(0),
                    &Command::PromoteGovernor { kind, promotion: p }
                )
                .is_err()
            );
        }
        assert_eq!(
            g.players.get(PlayerId(0)).unwrap().governors[0]
                .promotions
                .len(),
            5
        );
    }
}
#[test]
fn full_roster_has_unique_keys_and_real_categories() {
    let keys: std::collections::BTreeSet<_> = d::CITY_STATE_ROSTER
        .iter()
        .map(|s| s.identity.key())
        .collect();
    assert_eq!(keys.len(), 48);
    for def in d::CITY_STATE_ROSTER {
        assert_eq!(d::city_state_definition(def.identity).ability, def.ability);
    }
    assert_eq!(
        d::city_state_definition(CityStateIdentity::Nalanda).content,
        "babylon"
    );
    assert_eq!(
        d::city_state_definition(CityStateIdentity::Mogadishu).content,
        "portugal"
    );
}
#[test]
fn levy_options_only_offer_an_executable_quote() {
    use c6_sim::{
        action_space::Availability,
        engine::{Command as EngineCommand, Error, Simulator},
        systems::SystemCommand,
    };

    let (mut rules, mut game, _) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let cs = PlayerId(2);
    let levy = Command::LevyArmy { city_state: cs };
    let order = EngineCommand::System(SystemCommand::Diplomacy(levy.clone()));
    let gold = 2_000;
    rules.units.get_mut(UnitKind::Warrior).unwrap().cost = 4_100;
    let player = game.players.get_mut(actor).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Sumeria));
    player.leader = Some(LeaderKind::Gilgamesh);
    player.envoys.insert(cs, 3);
    player.gold.set_cents(gold + 1);
    let plot = game
        .board
        .ids()
        .find(|id| {
            let tile = game.board.get(*id).unwrap();
            tile.owner.is_none()
                && c6_sim::query::is_passable_land(tile)
                && game.units.iter().all(|(_, unit)| unit.plot != *id)
                && [actor, rival]
                    .iter()
                    .all(|&p| !game.players.get(p).unwrap().visible.contains(id))
        })
        .unwrap();
    let builder_plot = game
        .board
        .ids()
        .find(|&candidate| {
            candidate != plot
                && game
                    .board
                    .get(candidate)
                    .is_some_and(c6_sim::query::is_passable_land)
        })
        .unwrap();
    let state = game.players.get_mut(cs).unwrap();
    for id in std::mem::take(&mut state.units) {
        game.units.remove(id);
    }
    let builder = game.units.insert(Unit {
        owner: cs,
        kind: UnitKind::Builder,
        plot: builder_plot,
        hp: 100,
        charges: 3,
        ..Unit::default()
    });
    state.units.push(builder);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let assert_offer = |sim: &mut Simulator, expected| {
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert_eq!(view.levy_quote(cs), expected);
        assert_eq!(
            view.diplomatic_availability(&levy),
            expected.map(|_| Availability::Known)
        );
        assert_eq!(view.allows(&order).unwrap(), expected.is_some());
        assert_eq!(
            view.diplomatic_peer_options(cs)
                .iter()
                .any(|family| family.choices.contains(&order)),
            expected.is_some()
        );
    };
    let assert_rejected = |sim: &mut Simulator, reason| {
        let before = serde_json::to_vec(&sim.game).unwrap();
        assert!(matches!(
            sim.execute(actor, order.clone()),
            Err(Error::Invalid(error)) if error == reason
        ));
        assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
    };
    let unavailable = "no eligible army or insufficient levy gold";
    assert_offer(&mut sim, None);
    assert_rejected(&mut sim, unavailable);
    let rival_options = |sim: &mut Simulator| {
        sim.game.active_player = rival;
        let view = sim.player_view().unwrap();
        assert!(!view.is_visible(plot));
        let options = view.diplomatic_peer_options(cs);
        sim.game.active_player = actor;
        serde_json::to_vec(&options).unwrap()
    };
    let rival_before = rival_options(&mut sim);
    let warrior = sim.game.units.insert(Unit {
        owner: cs,
        kind: UnitKind::Warrior,
        plot,
        hp: 77,
        ..Unit::default()
    });
    sim.game.players.get_mut(cs).unwrap().units.push(warrior);
    assert_eq!(rival_options(&mut sim), rival_before);
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(plot));
    assert!(!c6_sim::visibility::unit_visible(
        &sim.rules, &sim.game, actor, warrior
    ));
    assert_offer(&mut sim, Some(gold));

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(gold);
    assert_offer(&mut sim, None);
    assert_rejected(&mut sim, unavailable);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(gold + 1);
    sim.game.diplomacy.relation_mut(actor, cs).at_war = true;
    assert_offer(&mut sim, None);
    assert_rejected(&mut sim, "levy requires peaceful suzerainty");
    sim.game.diplomacy.relation_mut(actor, cs).at_war = false;

    sim.execute(actor, order.clone()).unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 1);
    assert_eq!(sim.game.units.get(warrior).unwrap().owner, actor);
    assert_eq!(sim.game.units.get(warrior).unwrap().hp, 77);
    assert_eq!(sim.game.units.get(builder).unwrap().owner, cs);
    let record = sim.game.systems.diplomacy.levies.last().unwrap();
    assert_eq!(record.units, [warrior]);
    assert_eq!(record.paid, gold);
    assert_eq!(record.stock_turns_remaining, Some(30));
    assert_offer(&mut sim, None);
    assert_rejected(&mut sim, "army already levied");
}
#[test]
fn low_loyalty_thresholds_and_age_pressure() {
    let (r, mut g, c) = fixture();
    for (loyalty, yield_penalty, growth_penalty) in [
        (100, 0, 0),
        (76, 0, 0),
        (75, -25, -25),
        (51, -25, -25),
        (50, -50, -75),
        (26, -50, -75),
        (25, -100, -100),
        (0, -100, -100),
    ] {
        g.cities.get_mut(c).unwrap().loyalty = loyalty;
        assert_eq!(d::loyalty_yield_percent(&g, c), yield_penalty);
        assert_eq!(d::loyalty_growth_percent(&g, c), growth_penalty);
    }
    g.systems
        .environment
        .eras
        .entry(PlayerId(0))
        .or_default()
        .age = c6_sim::environment::Age::Dark;
    let dark = d::citizen_pressure(&r, &g, c)[&PlayerId(0)];
    g.systems
        .environment
        .eras
        .get_mut(&PlayerId(0))
        .unwrap()
        .age = c6_sim::environment::Age::Golden;
    assert_eq!(d::citizen_pressure(&r, &g, c)[&PlayerId(0)], dark * 3);
}

#[test]
fn ordinary_revolt_resets_loyalty_and_free_city_resistance_offsets_pressure() {
    let (rules, mut game, city) = fixture();
    super::disable_domination(&mut game);
    let owner = PlayerId(0);
    let rival = PlayerId(1);
    let city_state = PlayerId(2);
    let center = game.cities.get(city).unwrap().plot;
    let nearby = game
        .board
        .neighbors(center)
        .into_iter()
        .find(|&plot| game.board.get(plot).unwrap().city.is_none())
        .unwrap();
    let source = add_city(&mut game, rival, nearby, 30);
    *game.board.get_mut(center).unwrap() = Plot {
        terrain: Terrain::Grassland,
        city: Some(city),
        owner: Some(owner),
        ..Plot::default()
    };
    let target = game.cities.get_mut(city).unwrap();
    target.population = 1;
    target.loyalty = 1;
    for actor in [owner, rival] {
        let player = game.players.get_mut(actor).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    for id in [city, source] {
        c6_sim::production::select(
            &rules,
            &mut game,
            id,
            Production::Unit(UnitKind::Warrior.into()),
        )
        .unwrap();
    }
    let before = d::loyalty_breakdown(&rules, &game, city);
    assert_eq!(before.free_city, 0);
    assert!(before.total() < 0);
    let city_state_capital = game.players.get(city_state).unwrap().capital.unwrap();
    let city_state_loyalty = d::loyalty_breakdown(&rules, &game, city_state_capital);
    assert_eq!(city_state_loyalty.city_state, 20);
    assert_eq!(city_state_loyalty.free_city, 0);

    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let free = free_cities(&sim.game);
    for actor in [owner, rival, city_state, free] {
        sim.execute(actor, engine::Command::EndTurn).unwrap();
    }
    let independent = sim.game.cities.get(city).unwrap();
    assert_eq!(independent.owner, free);
    assert_eq!(independent.loyalty, 100);
    assert!(!sim.game.systems.diplomacy.defections.contains_key(&city));
    assert!(
        !sim.game
            .systems
            .diplomacy
            .free_city_pressure_units
            .contains_key(&city)
    );

    for actor in [owner, rival] {
        sim.execute(actor, engine::Command::EndTurn).unwrap();
    }
    let breakdown = d::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(breakdown.city_state, 0);
    assert_eq!(breakdown.free_city, 10);
    assert_eq!(breakdown.population, -20);
    let mut without_resistance = breakdown.clone();
    without_resistance.free_city = 0;
    assert_eq!(breakdown.total(), without_resistance.total() + 10);
    let pressure = d::citizen_pressure(&sim.rules, &sim.game, city);
    assert!(pressure[&free] > 0);
    sim.execute(city_state, engine::Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, free);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty,
        100 + breakdown.total()
    );
    assert_eq!(
        sim.game.systems.diplomacy.free_city_pressure_units[&city],
        pressure
            .into_iter()
            .filter(|(owner, _)| *owner != free)
            .collect()
    );
    assert!(!sim.game.systems.diplomacy.defections.contains_key(&city));
}

#[test]
fn starvation_costs_loyalty_while_the_city_draws_down_its_food_reserves() {
    let (rules, mut game, city) = fixture();
    let owner = PlayerId(0);
    let center = game.cities.get(city).unwrap().plot;
    *game.board.get_mut(center).unwrap() = Plot {
        terrain: Terrain::Grassland,
        city: Some(city),
        owner: Some(owner),
        ..Plot::default()
    };
    let site = game.cities.get_mut(city).unwrap();
    site.population = 2;
    site.food = FoodBank::from_hundredths(300);
    site.loyalty = 76;
    for actor in [owner, PlayerId(1)] {
        let player = game.players.get_mut(actor).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }

    assert_eq!(c6_sim::query::city_yields(&rules, &game, city).food, 200);
    let preview = d::loyalty_breakdown(&rules, &game, city);
    assert_eq!(preview.starvation, -4);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    assert_eq!(
        sim.player_view().unwrap().city_loyalty(city).as_ref(),
        Some(&preview)
    );
    sim.execute(
        owner,
        engine::Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    )
    .unwrap();
    let free = free_cities(&sim.game);
    sim.execute(owner, engine::Command::EndTurn).unwrap();
    assert_eq!(
        sim.game.cities.get(city).unwrap().food,
        FoodBank::from_hundredths(300)
    );
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 76);
    for actor in [PlayerId(1), PlayerId(2), free] {
        sim.execute(actor, engine::Command::EndTurn).unwrap();
    }
    assert_eq!(
        sim.game.cities.get(city).unwrap().food,
        FoodBank::from_hundredths(100)
    );
    assert_eq!(sim.game.cities.get(city).unwrap().population, 2);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty,
        76 + preview.total()
    );

    // Losing a citizen restores the projected balance for the next activation.
    sim.game.cities.get_mut(city).unwrap().loyalty = 76;
    for actor in [owner, PlayerId(1), PlayerId(2), free] {
        sim.execute(actor, engine::Command::EndTurn).unwrap();
    }
    assert_eq!(sim.game.cities.get(city).unwrap().population, 1);
    assert_eq!(
        sim.game.cities.get(city).unwrap().food,
        FoodBank::from_hundredths(1300)
    );
    assert_eq!(
        c6_sim::query::city_yields(&sim.rules, &sim.game, city).food,
        200
    );
    let recovered = d::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(recovered.starvation, 0);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty,
        76 + recovered.total() + preview.starvation
    );
}

#[test]
fn government_infrastructure_loyalty_tracks_construction_pillage_governors_and_transfer() {
    let (rules, mut game, city) = fixture();
    let rules = std::sync::Arc::new(rules);
    let owner = PlayerId(0);
    let other = add_city(&mut game, owner, PlotId(2), 2);
    let plot = PlotId(1);
    let plaza = game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::GovernmentPlaza,
        construction: ConstructionStatus::Placed,
        ..District::default()
    });
    let site = game.cities.get_mut(city).unwrap();
    site.population = 10;
    site.districts.push(plaza);
    site.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.district = Some(plaza);
    tile.owner = Some(owner);

    let assert_infrastructure = |game: &Game, local: i32, remote: i32| {
        let sim = Simulator {
            rules: rules.clone(),
            game: game.clone(),
        };
        let observed = sim.player_view().unwrap();
        for (id, expected) in [(city, local), (other, remote)] {
            let breakdown = d::loyalty_breakdown(&rules, game, id);
            assert_eq!(breakdown.infrastructure, expected);
            assert_eq!(observed.city_loyalty(id), Some(breakdown));
            assert_eq!(
                c6_sim::ordinary_content::loyalty_per_turn(&rules, game, id),
                expected
            );
        }
    };
    assert_infrastructure(&game, 0, 0);
    game.districts.get_mut(plaza).unwrap().construction = ConstructionStatus::Complete;
    assert_infrastructure(&game, 8, 0);
    game.districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .install(BuildingKind::AudienceChamber);
    assert_infrastructure(&game, 6, -2);

    game.players.get_mut(owner).unwrap().governor_titles = 1;
    d::apply(
        &rules,
        &mut game,
        owner,
        Command::AppointGovernor {
            kind: GovernorKind::Magnus,
            city: other,
        },
    );
    assert!(d::established_governor(&game, other).is_none());
    assert_infrastructure(&game, 6, 0);
    d::apply(
        &rules,
        &mut game,
        owner,
        Command::AssignGovernor {
            kind: GovernorKind::Magnus,
            city: None,
        },
    );
    assert_infrastructure(&game, 6, -2);

    game.districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::AudienceChamber, true);
    assert_infrastructure(&game, 8, 0);
    let district = game.districts.get_mut(plaza).unwrap();
    district
        .buildings
        .set_pillaged(BuildingKind::AudienceChamber, false);
    district.pillaged = true;
    assert_infrastructure(&game, 0, 0);
    game.districts.get_mut(plaza).unwrap().pillaged = false;
    assert_infrastructure(&game, 6, -2);

    assert_eq!(d::loyalty_breakdown(&rules, &game, city).starvation, -4);
    engine::transfer_city(&rules, &mut game, city, PlayerId(1)).unwrap();
    assert!(!game.districts.contains(plaza));
    let transferred = d::loyalty_breakdown(&rules, &game, city);
    assert_eq!(transferred.infrastructure, 0);
    assert_eq!(transferred.starvation, -4);
    assert_eq!(d::loyalty_breakdown(&rules, &game, other).infrastructure, 0);
}

#[test]
fn building_dependent_envoy_tiers() {
    let (r, mut g, c) = fixture();
    let cs = PlayerId(2);
    let state = g.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.identity = CityStateIdentity::Geneva;
    state.category = d::CityStateCategory::Scientific;
    g.players.get_mut(PlayerId(0)).unwrap().envoys.insert(cs, 6);
    assert_eq!(d::envoy_city_yield_amount(&r, &g, c, cs), 0);
    let district = g.districts.insert(District {
        fortification: None,
        layout: Default::default(),
        city: c,
        kind: DistrictKind::Campus,
        plot: PlotId(1),
        buildings: [
            BuildingKind::Library,
            BuildingKind::University,
            BuildingKind::ResearchLab,
        ]
        .into(),
        pillaged: false,
        naval_access_while_pillaged: false,
        construction: Default::default(),
        construction_cost: 0,
        construction_cost_is_fixed: false,
    });
    g.cities.get_mut(c).unwrap().districts.push(district);
    assert_eq!(d::envoy_city_yield_amount(&r, &g, c, cs), 600);
    g.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(d::envoy_city_yield_amount(&r, &g, c, cs), 0);
}

#[test]
fn influence_quote_and_settlement_cover_all_government_tiers_and_speeds() {
    let (rules, game, _) = fixture();
    let rules = std::sync::Arc::new(rules);
    let actor = PlayerId(0);
    for (government, gain, standard_threshold, envoys) in [
        (GovernmentKind::Chiefdom, 100, 100, 1),
        (GovernmentKind::ClassicalRepublic, 300, 100, 1),
        (GovernmentKind::MerchantRepublic, 500, 150, 2),
        (GovernmentKind::Democracy, 700, 200, 3),
        (GovernmentKind::DigitalDemocracy, 900, 250, 4),
    ] {
        for (saved_speed, percent) in [(50, 50), (67, 67), (0, 100), (150, 150), (300, 300)] {
            let mut game = game.clone();
            game.systems.environment.speed_percent = saved_speed;
            let player = game.players.get_mut(actor).unwrap();
            player.government = Some(government);
            player.unassigned_envoys = 0;
            let threshold = standard_threshold * percent;
            let bank = threshold - gain as i32 - 1;
            game.systems.diplomacy.envoy_influence.insert(actor, bank);
            let sim = Simulator {
                rules: rules.clone(),
                game,
            };
            let view = sim.player_view().unwrap();
            assert_eq!(view.banked_envoy_influence(), bank);
            assert_eq!(
                view.envoy_influence_progress(),
                Some(d::EnvoyInfluenceProgress {
                    bank,
                    gain_per_round: gain,
                    threshold,
                    envoys_per_award: envoys,
                }),
                "{government}, {percent}%"
            );
            let mut game = sim.game;
            d::advance_envoy_influence(&rules, &mut game);
            assert_eq!(game.players.get(actor).unwrap().unassigned_envoys, 0);
            assert_eq!(
                game.systems.diplomacy.envoy_influence[&actor],
                threshold - 1
            );
            d::advance_envoy_influence(&rules, &mut game);
            assert_eq!(game.players.get(actor).unwrap().unassigned_envoys, envoys);
            assert_eq!(
                game.systems.diplomacy.envoy_influence[&actor],
                gain as i32 - 1
            );
        }
    }
}

#[test]
fn promoted_queries_require_establishment_and_actual_context() {
    let (_, mut g, c) = fixture();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .governors
        .push(Governor {
            city: Some(c),
            promotions: [Promotion::Contractor, Promotion::RenewableSubsidizer].into(),
            established_turn: 5,
            ..Governor::new(GovernorKind::Reyna)
        });
    assert_eq!(d::district_purchase_currency(&g, c), None);
    g.turn = 5;
    assert_eq!(
        d::district_purchase_currency(&g, c),
        Some(d::GovernorPurchaseCurrency::Gold)
    );
    assert_eq!(d::renewable_extra_power(&g, c), 0);
    g.board.get_mut(PlotId(0)).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::SolarFarm,
        pillaged: false,
    });
    assert_eq!(d::renewable_extra_power(&g, c), 2);
}
#[test]
fn first_contact_is_one_envoy_once_and_levy_loss_returns_immediately() {
    let (r, mut g, _) = fixture();
    let actor = PlayerId(0);
    let cs = PlayerId(2);
    g.systems.diplomacy.first_meet_envoys.remove(&cs);
    g.players.get_mut(PlayerId(1)).unwrap().envoys.remove(&cs);
    let initial = g
        .players
        .get(actor)
        .unwrap()
        .envoys
        .get(&cs)
        .copied()
        .unwrap_or(0);
    d::on_players_met(&r, &mut g, actor, cs);
    d::on_players_met(&r, &mut g, actor, cs);
    d::on_players_met(&r, &mut g, PlayerId(1), cs);
    assert_eq!(g.players.get(actor).unwrap().envoys[&cs], initial + 1);
    assert_eq!(g.players.get(PlayerId(1)).unwrap().envoys.get(&cs), None);
    g.players.get_mut(actor).unwrap().envoys.insert(cs, 3);
    g.players.get_mut(actor).unwrap().gold.set_cents(100000);
    let ids: Vec<_> = g.players.get(cs).unwrap().units.clone();
    let legal_plots: Vec<_> = g
        .board
        .ids()
        .filter(|&plot| {
            let tile = g.board.get(plot).unwrap();
            tile.owner.is_none()
                && c6_sim::query::is_passable_land(tile)
                && g.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .take(ids.len())
        .collect();
    for (&id, plot) in ids.iter().zip(legal_plots) {
        g.units.get_mut(id).unwrap().plot = plot;
    }
    d::levy_army(&r, &mut g, actor, cs);
    g.players.get_mut(PlayerId(1)).unwrap().envoys.insert(cs, 3);
    g.players.get_mut(PlayerId(1)).unwrap().unassigned_envoys = 1;
    d::apply(
        &r,
        &mut g,
        PlayerId(1),
        Command::SendEnvoy { city_state: cs },
    );
    for id in ids {
        assert_eq!(g.units.get(id).unwrap().owner, cs);
    }
    assert!(g.systems.diplomacy.levies[0].returned);
}
#[test]
fn special_improvement_conditions_apply_after_loss_of_suzerainty() {
    let (r, mut g, c) = fixture();
    let actor = PlayerId(0);
    let cs = PlayerId(2);
    let state = g.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.identity = CityStateIdentity::Nalanda;
    state.category = d::CityStateCategory::Scientific;
    g.players.get_mut(actor).unwrap().envoys.insert(cs, 3);
    let plot = PlotId(0);
    g.board.get_mut(plot).unwrap().hills = false;
    g.board.get_mut(plot).unwrap().feature = None;
    assert!(
        d::validate_special_improvement(&g, actor, c, plot, ImprovementKind::Mahavihara).is_ok()
    );
    g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Mahavihara,
        pillaged: false,
    });
    let nearby = g.board.neighbors(plot)[0];
    let district = g.districts.insert(District {
        city: c,
        plot: nearby,
        kind: DistrictKind::Campus,
        ..District::default()
    });
    g.board.get_mut(nearby).unwrap().district = Some(district);
    g.players.get_mut(actor).unwrap().envoys.clear();
    assert_eq!(d::special_improvement_yields(&r, &g, c, plot).science, 100);
    g.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::ScientificTheory);
    assert_eq!(d::special_improvement_yields(&r, &g, c, plot).science, 200);
}
#[test]
fn persisted_promotions_require_their_actual_branch() {
    let mut governor = Governor {
        promotions: [
            Promotion::AirDefenseInitiative,
            Promotion::GarrisonCommander,
        ]
        .into(),
        ..Governor::new(GovernorKind::Victor)
    };
    assert!(d::validate_governor_promotions(&governor).is_err());
    governor
        .promotions
        .extend([Promotion::DefenseLogistics, Promotion::Embrasure]);
    d::validate_governor_promotions(&governor).unwrap();
}
#[test]
fn every_citystate_ability_requires_unique_peaceful_suzerainty() {
    let (_, mut g, _) = fixture();
    let actor = PlayerId(0);
    let cs = PlayerId(2);
    for def in d::CITY_STATE_ROSTER {
        let state = g.systems.diplomacy.city_states.get_mut(&cs).unwrap();
        state.identity = def.identity;
        state.category = def.category;
        g.players.get_mut(actor).unwrap().envoys.insert(cs, 3);
        g.players.get_mut(PlayerId(1)).unwrap().envoys.remove(&cs);
        assert!(
            d::has_suzerain_ability(&g, actor, def.ability),
            "{}",
            def.identity.key()
        );
        g.players.get_mut(PlayerId(1)).unwrap().envoys.insert(cs, 3);
        assert!(
            !d::has_suzerain_ability(&g, actor, def.ability),
            "tie {}",
            def.identity.key()
        );
    }
}
#[test]
fn governor_effect_families_read_city_context() {
    let (r, mut g, c) = fixture();
    let actor = PlayerId(0);
    let assign = |g: &mut Game, kind: GovernorKind| {
        g.players.get_mut(actor).unwrap().governors = vec![Governor {
            city: Some(c),
            promotions: Promotion::ALL
                .into_iter()
                .filter(|p| p.kind() == kind)
                .collect(),
            established_turn: 0,
            ..Governor::new(kind)
        }];
    };
    assign(&mut g, GovernorKind::Magnus);
    assert_eq!(d::strategic_resource_requirement_percent(&g, c), 20);
    assert_eq!(d::growth_percent(&g, c), 20);
    assert_eq!(d::incoming_domestic_route_food(&g, c), 200);
    assert!(d::regional_industrial_stacks(&g, c));
    assign(&mut g, GovernorKind::Victor);
    assert_eq!(d::defensive_unit_bonus(&g, actor, PlotId(0)), 5);
    assert_eq!(d::anti_air_bonus(&g, actor, PlotId(0)), 25);
    assert_eq!(d::extra_city_ranged_attacks(&g, c), 1);
    assert!(d::prevents_siege(&g, c));
    assert_eq!(
        d::production_percent(&g, c, &Production::Project(ProjectKind::BuildNuclearDevice)),
        30
    );
    assign(&mut g, GovernorKind::Moksha);
    assert_eq!(d::building_completion_faith(&g, c, 20000), 5000);
    assert_eq!(d::religious_extra_promotions(&g, c, UnitKind::Apostle), 1);
    assert_eq!(
        d::religious_extra_promotions(&g, c, UnitKind::Missionary),
        0
    );
    assert_eq!(
        d::district_purchase_currency(&g, c),
        Some(d::GovernorPurchaseCurrency::Faith)
    );
    assign(&mut g, GovernorKind::Pingala);
    assert_eq!(
        d::production_percent(
            &g,
            c,
            &Production::Project(ProjectKind::LaunchEarthSatellite)
        ),
        30
    );
    assert_eq!(
        d::production_percent(&g, c, &Production::Project(ProjectKind::BuildNuclearDevice)),
        0
    );
    assert_eq!(d::great_people_percent(&g, c), 100);
    assert_eq!(
        d::great_work_tourism_percent(&g, c, c6_sim::culture::WorkKind::Relic),
        0
    );
    assert_eq!(
        d::great_work_tourism_percent(&g, c, c6_sim::culture::WorkKind::Writing),
        100
    );
    assign(&mut g, GovernorKind::Liang);
    assert!(d::environmental_damage_immune(&g, c));
    assert!(d::allows_improvement(&g, c, ImprovementKind::Fishery));
    assert_eq!(d::city_housing(&r, &g, c), 0);
    let district = g.districts.insert(District {
        city: c,
        kind: DistrictKind::Aqueduct,
        plot: PlotId(1),
        ..District::default()
    });
    g.cities.get_mut(c).unwrap().districts.push(district);
    assert_eq!(d::city_housing(&r, &g, c), 2);
    assign(&mut g, GovernorKind::Amani);
    assert_eq!(d::spy_defense_levels(&g, c), 3);
}
#[test]
fn city_state_standings_and_private_diplomacy_follow_the_active_players_knowledge() {
    let (r, mut g, c) = fixture();
    let actor = PlayerId(0);
    let foreign = PlayerId(1);
    let cs = PlayerId(2);
    g.players
        .get_mut(foreign)
        .unwrap()
        .governors
        .push(Governor {
            city: None,
            promotions: [Promotion::BlackMarketeer].into(),
            ..Governor::new(GovernorKind::Magnus)
        });
    g.systems
        .diplomacy
        .city_states
        .get_mut(&cs)
        .unwrap()
        .quests
        .insert(foreign, d::Quest::TrainUnit(UnitKind::Warrior));
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let foreign_city = sim.game.players.get(cs).unwrap().capital.unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.met.remove(&foreign);
    player.met.remove(&cs);
    player.envoys.insert(cs, 3);
    sim.game
        .players
        .get_mut(foreign)
        .unwrap()
        .envoys
        .insert(cs, 3);
    let view = sim.player_view().unwrap();
    assert!(view.owned_governor(GovernorKind::Magnus).is_none());
    assert!(view.city_loyalty(c).is_some());
    assert!(view.city_loyalty(foreign_city).is_none());
    assert!(view.city_state(cs).is_none());
    assert!(view.city_state_quest(cs).is_none());

    sim.game.players.get_mut(actor).unwrap().met.insert(cs);
    let view = sim.player_view().unwrap();
    let standings = view.city_state(cs).unwrap();
    assert_eq!(standings.highest_envoys, 3);
    assert_eq!(standings.tied_leaders, 2);
    assert!(standings.known_rival_envoys.is_empty());
    assert_eq!(standings.known_suzerain, None);
    assert_eq!(view.city_state_quest(cs), None);

    sim.game
        .players
        .get_mut(foreign)
        .unwrap()
        .envoys
        .insert(cs, 5);
    let standings = sim.player_view().unwrap().city_state(cs).unwrap();
    assert_eq!(standings.highest_envoys, 5);
    assert_eq!(standings.tied_leaders, 1);
    assert!(standings.known_rival_envoys.is_empty());
    assert_eq!(standings.known_suzerain, None);

    sim.game.players.get_mut(actor).unwrap().met.insert(foreign);
    let view = sim.player_view().unwrap();
    let standings = view.city_state(cs).unwrap();
    assert_eq!(standings.known_rival_envoys.get(&foreign), Some(&5));
    assert_eq!(standings.known_suzerain, Some(foreign));
    assert_eq!(view.city_state_quest(cs), None);

    sim.game.active_player = foreign;
    let view = sim.player_view().unwrap();
    let governor = view.owned_governor(GovernorKind::Magnus).unwrap();
    assert!(governor.promotions.contains_id(Promotion::BlackMarketeer));
    assert_eq!(
        view.city_state_quest(cs),
        Some(&d::Quest::TrainUnit(UnitKind::Warrior))
    );
}
#[test]
fn final_city_loss_clears_envoys_and_liberation_restores_era_suzerainty() {
    use c6_sim::systems::{CaptureDisposition, PendingCapture, SystemCommand};

    let (rules, game, _) = fixture();
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let actor = PlayerId(0);
    let cs = PlayerId(2);
    let city = sim.game.players.get(cs).unwrap().capital.unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .envoys
        .insert(cs, 8);
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .envoys
        .insert(cs, 7);
    engine::transfer_city(&sim.rules, &mut sim.game, city, actor).unwrap();
    assert!(!sim.game.players.get(cs).unwrap().alive);
    assert_eq!(d::suzerain(&sim.game, cs), None);
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .envoys
            .contains_key(&cs)
    );
    sim.game.world.era = Era::Renaissance;
    sim.game.active_player = actor;
    sim.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor: actor,
            previous_owner: cs,
        },
    );
    sim.execute(
        actor,
        engine::Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Liberate,
        }),
    )
    .unwrap();
    assert!(sim.game.players.get(cs).unwrap().alive);
    assert_eq!(d::effective_envoys(&sim.game, actor, cs), 6);
    assert_eq!(d::suzerain(&sim.game, cs), Some(actor));
}

#[test]
fn customized_governments_use_their_installed_influence_tier() {
    for stock in [
        GovernmentKind::Chiefdom,
        GovernmentKind::ClassicalRepublic,
        GovernmentKind::Monarchy,
        GovernmentKind::Democracy,
        GovernmentKind::DigitalDemocracy,
    ] {
        let (mut rules, game, _) = fixture();
        rules
            .governments
            .insert(GovernmentKind::Theocracy, rules.governments[stock].clone());
        let mut control = game.clone();
        let mut renamed = game;
        for (game, key) in [
            (&mut control, stock),
            (&mut renamed, GovernmentKind::Theocracy),
        ] {
            let p = game.players.get_mut(PlayerId(0)).unwrap();
            p.government = Some(key);
            p.government_history = c6_sim::government::initial_history(Some(key));
            p.last_adopted_government_by_tier =
                c6_sim::government::initial_tier_history(&rules, Some(key));
            p.unassigned_envoys = 0;
            game.systems
                .diplomacy
                .envoy_influence
                .insert(PlayerId(0), 24900);
        }
        let rng = control.rng.clone();
        for _ in 0..2 {
            d::advance_envoy_influence(&rules, &mut control);
            d::advance_envoy_influence(&rules, &mut renamed);
            assert_eq!(
                control.systems.diplomacy.envoy_influence,
                renamed.systems.diplomacy.envoy_influence,
                "{stock}"
            );
            assert_eq!(
                control.players.get(PlayerId(0)).unwrap().unassigned_envoys,
                renamed.players.get(PlayerId(0)).unwrap().unassigned_envoys,
                "{stock}"
            );
        }
        assert_eq!(control.rng, rng);
        assert_eq!(renamed.rng, rng);
    }
}

fn install_training_site(game: &mut Game, city: CityId, keys: &[BuildingKind]) -> DistrictId {
    let state = game.cities.get(city).unwrap();
    let owner = state.owner;
    let plot = game
        .board
        .neighbors(state.plot)
        .into_iter()
        .find(|&plot| {
            let tile = game.board.get(plot).unwrap();
            tile.city.is_none() && tile.district.is_none() && tile.owner.is_none()
        })
        .unwrap();
    let id = game.districts.insert(District {
        city,
        kind: DistrictKind::Encampment,
        plot,
        buildings: keys.iter().copied().collect(),
        ..District::default()
    });
    let state = game.cities.get_mut(city).unwrap();
    state.districts.push(id);
    state.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.district = Some(id);
    id
}

fn station_nihang(game: &mut Game, owner: PlayerId, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        plot,
        kind: UnitKind::Nihang,
        hp: 100,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

#[test]
fn stock_nihang_strength_tracks_distinct_live_training_tiers_and_city_ownership() {
    use c6_sim::{query::unit_stats, tactics::city_defense_strength};

    let (rules, mut game, home) = fixture();
    let owner = game.cities.get(home).unwrap().owner;
    let rival = PlayerId(1);
    let center = game.cities.get(home).unwrap().plot;
    let nihang = station_nihang(&mut game, owner, center);
    let rival_nihang = station_nihang(&mut game, rival, PlotId(3));
    assert!(!d::citystate_unit_available(&game, owner, UnitKind::Nihang));

    game.systems.diplomacy.nihang_training.insert(
        owner,
        [
            BuildingKind::Barracks,
            BuildingKind::Armory,
            BuildingKind::MilitaryAcademy,
        ]
        .into(),
    );
    let base_defense = city_defense_strength(&rules, &game, home);
    let assert_strength = |game: &Game, melee| {
        assert_eq!(unit_stats(&rules, game, nihang).unwrap().melee, melee);
        assert_eq!(d::nihang_strength(game, owner), melee);
        assert_eq!(
            city_defense_strength(&rules, game, home),
            base_defense + melee - 25
        );
    };
    assert_strength(&game, 25);

    let primary_city = add_city(&mut game, owner, PlotId(20), 1);
    let primary = install_training_site(
        &mut game,
        primary_city,
        &[
            BuildingKind::Barracks,
            BuildingKind::Armory,
            BuildingKind::MilitaryAcademy,
        ],
    );
    let backup_city = add_city(&mut game, owner, PlotId(30), 1);
    let backup = install_training_site(&mut game, backup_city, &[BuildingKind::BasilikoiPaides]);
    assert_strength(&game, 70);

    let primary_site = game.districts.get_mut(primary).unwrap();
    primary_site.pillaged = true;
    assert_strength(&game, 70);
    game.districts
        .get_mut(primary)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Barracks, true);
    assert_strength(&game, 70);

    let backup_site = game.districts.get_mut(backup).unwrap();
    backup_site.construction = ConstructionStatus::Placed;
    assert_strength(&game, 55);
    let backup_site = game.districts.get_mut(backup).unwrap();
    backup_site.construction = ConstructionStatus::Complete;
    backup_site
        .buildings
        .set_pillaged(BuildingKind::BasilikoiPaides, true);
    assert_strength(&game, 55);
    game.districts
        .get_mut(backup)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::BasilikoiPaides, false);
    assert_strength(&game, 70);

    engine::transfer_city(&rules, &mut game, primary_city, rival).unwrap();
    game.players
        .get_mut(owner)
        .unwrap()
        .cities
        .push(primary_city);
    assert_strength(&game, 40);
    assert_eq!(unit_stats(&rules, &game, rival_nihang).unwrap().melee, 55);

    let buildings = &mut game.districts.get_mut(backup).unwrap().buildings;
    buildings.remove(BuildingKind::BasilikoiPaides);
    buildings.install(BuildingKind::Stable);
    assert_strength(&game, 25);
}

#[test]
fn nihang_strength_uses_current_trainable_buildings_after_restore() {
    let (rules, mut game, home) = fixture();
    let owner = game.cities.get(home).unwrap().owner;
    let center = game.cities.get(home).unwrap().plot;
    let nihang = station_nihang(&mut game, owner, center);
    install_training_site(
        &mut game,
        home,
        &[BuildingKind::BasilikoiPaides, BuildingKind::Armory],
    );
    let strength = |game: &Game| {
        c6_sim::query::unit_stats(&rules, game, nihang)
            .unwrap()
            .melee
    };
    assert_eq!(strength(&game), 55);

    let saved = serde_json::to_string(&game.systems.diplomacy).unwrap();
    game.systems.diplomacy = serde_json::from_str(&saved).unwrap();
    assert_eq!(strength(&game), 55);
}

#[test]
fn stock_nihang_purchase_records_current_strength_once() {
    use c6_sim::{production, query, tactics::RepairTarget};

    let (rules, mut game, city) = fixture();
    let owner = game.cities.get(city).unwrap().owner;
    let center = game.cities.get(city).unwrap().plot;
    let lahore = PlayerId(2);
    let state = game.systems.diplomacy.city_states.get_mut(&lahore).unwrap();
    state.identity = CityStateIdentity::Lahore;
    state.category = d::city_state_definition(CityStateIdentity::Lahore).category;
    let player = game.players.get_mut(owner).unwrap();
    player.envoys.insert(lahore, 3);
    player.faith = 100_000.into();
    game.board.get_mut(center).unwrap().terrain = Terrain::Grassland;
    let district = install_training_site(
        &mut game,
        city,
        &[BuildingKind::Barracks, BuildingKind::Armory],
    );
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Armory, true);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    assert!(d::citystate_unit_available(
        &sim.game,
        owner,
        UnitKind::Nihang
    ));
    sim.execute(
        owner,
        engine::Command::Purchase {
            city,
            item: Production::Unit(UnitKind::Nihang.into()),
            currency: engine::Currency::Faith,
        },
    )
    .unwrap();
    let nihang = sim
        .game
        .units
        .iter()
        .find_map(|(id, unit)| (unit.owner == owner && unit.kind == UnitKind::Nihang).then_some(id))
        .unwrap();
    let assert_strengths = |sim: &Simulator, live| {
        assert_eq!(
            query::unit_stats(&sim.rules, &sim.game, nihang)
                .unwrap()
                .melee,
            live
        );
        assert_eq!(sim.game.systems.tactics.strongest_melee[&owner], 40);
    };
    assert_strengths(&sim, 40);

    let player = sim.game.players.get_mut(owner).unwrap();
    player.envoys.remove(&lahore);
    player
        .technologies
        .insert(TechnologyId::MilitaryEngineering);
    assert!(!d::citystate_unit_available(
        &sim.game,
        owner,
        UnitKind::Nihang
    ));
    let repair = Production::Repair(RepairTarget::Building {
        district,
        building: BuildingKind::Armory,
    });
    sim.execute(
        owner,
        engine::Command::SetProduction {
            city,
            production: repair.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &repair).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new(),
    ));
    assert_strengths(&sim, 55);

    let buildings = &mut sim.game.districts.get_mut(district).unwrap().buildings;
    buildings.set_pillaged(BuildingKind::Barracks, true);
    buildings.set_pillaged(BuildingKind::Armory, true);
    assert_strengths(&sim, 25);
}
