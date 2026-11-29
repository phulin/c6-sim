//! Independent public-rules profile; these checks do not establish native parity.
use c6_sim::diplomacy::CityStateIdentity;
use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::religion::BeliefId;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    civilization::{self, complete as civ},
    engine::{Command, GameEvent, ProductionSource, Simulator},
    government::GovernmentPhase,
    ids::*,
    model::*,
    modifier::{Condition, Effect, Modifier, Target},
    production::{self},
    query,
    research::{self, ResearchKind},
    rules::*,
    setup::{self, GameConfig},
    yields::Yields,
};
use std::sync::Arc;

fn fixture() -> (Simulator, CityId) {
    let mut r = Ruleset::stock();
    r.technologies
        .get_mut(&ResearchKey::Technology(TechnologyId::Pottery))
        .unwrap()
        .cost = 1_000_000;
    r.civics
        .get_mut(&ResearchKey::Civic(CivicId::CodeOfLaws))
        .unwrap()
        .cost = 1_000_000;
    r.projects.insert(
        ProjectKind::HarborShipping,
        ProjectDef {
            cost: 1_000_000,
            ..Default::default()
        },
    );
    let g = setup::new_game_with_roster(
        &r,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            victory_conditions: VictoryConditions::from_enabled(
                VictoryKind::ALL
                    .into_iter()
                    .filter(|&kind| kind != VictoryKind::Domination),
            ),
            ..Default::default()
        },
        &[civilization::CivilizationSelection {
            civilization: CivilizationKind::Babylon,
            leader: LeaderKind::Hammurabi,
        }],
    )
    .unwrap();
    let mut s = Simulator::new(Arc::new(r), g).unwrap();
    let actor = s.game.active_player;
    crate::founding::found_first_city(&mut s, actor);
    let city = s.game.players.get(actor).unwrap().cities[0];
    s.execute(
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Project(ProjectKind::HarborShipping),
        },
    )
    .unwrap();
    (s, city)
}
fn modifier(target: Target, science: i32) -> Modifier {
    Modifier {
        target,
        condition: Condition::Always,
        effect: Effect::YieldPercent(Yields {
            science,
            ..Yields::ZERO
        }),
    }
}
fn install_district(s: &mut Simulator, city: CityId, kind: DistrictKind) -> DistrictId {
    let plot = s
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&p| s.game.board.get(p).unwrap().district.is_none())
        .unwrap();
    let d = s.game.districts.insert(District {
        city,
        plot,
        kind,
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(d);
    c6_sim::fortifications::initialize_district(&s.rules, &mut s.game, d);
    s.game.board.get_mut(plot).unwrap().district = Some(d);
    d
}
fn completion(s: &mut Simulator, city: CityId, d: DistrictId, source: ProductionSource) {
    let district = s.game.districts.get(d).unwrap();
    let event = GameEvent::ProductionCompleted {
        actor: PlayerId(0),
        city,
        item: Production::District {
            kind: district.kind.clone(),
            plot: district.plot,
            layout: district.layout.clone(),
        },
        source,
        plaza_legacy_resolved: false,
    };
    civ::on_event(&s.rules, &mut s.game, event);
}
fn complete_on_turn(s: &mut Simulator, city: CityId, item: Production) {
    s.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: item,
        },
    )
    .unwrap();
    production::add(&s.rules, &mut s.game, city, 100_000).unwrap();
}
fn free_cities(game: &Game) -> PlayerId {
    game.players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0
}
fn resume_and_end(s: &mut Simulator) {
    let mut resumed =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    for actor in [PlayerId(0), free_cities(&s.game)] {
        let report = s.execute(actor, Command::EndTurn).unwrap();
        let replay = resumed.execute(actor, Command::EndTurn).unwrap();
        assert_eq!(report.events, replay.events);
    }
    assert_eq!(s.game.active_player, PlayerId(0));
    assert_eq!(s.snapshot_json().unwrap(), resumed.snapshot_json().unwrap());
    assert!(s.game.flow.pending_events.is_empty());
}
#[test]
fn recurring_empire_stage_uses_installed_government_and_preserves_instant_credit() {
    let (mut s, city) = fixture();
    let a = PlayerId(0);
    s.game
        .cities
        .get_mut(city)
        .unwrap()
        .modifiers
        .push(modifier(Target::City, 20));
    s.game.players.get_mut(a).unwrap().government = Some(GovernmentKind::Communism);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .government_history
        .insert(GovernmentKind::Communism, 1);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .last_adopted_government_by_tier
        .insert(3, GovernmentKind::Communism);
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -40);
    let local = query::city_yields(&s.rules, &s.game, city).science;
    assert_eq!(
        query::player_recurring_science(&s.rules, &s.game, a),
        local * 60 / 100
    );
    let rng = s.game.rng.clone();
    let before = s
        .game
        .players
        .get(a)
        .unwrap()
        .research
        .invested(&ResearchKey::Technology(TechnologyId::Pottery));
    research::credit_income(&s.rules, &mut s.game, a, ResearchKind::Technology, 101).unwrap();
    assert_eq!(
        s.game
            .players
            .get(a)
            .unwrap()
            .research
            .invested(&ResearchKey::Technology(TechnologyId::Pottery)),
        before + 101
    );
    assert_eq!(s.game.rng, rng);
    Arc::make_mut(&mut s.rules)
        .governments
        .get_mut(GovernmentKind::Communism)
        .unwrap()
        .modifiers
        .clear();
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -50);
    Arc::make_mut(&mut s.rules)
        .governments
        .get_mut(GovernmentKind::Communism)
        .unwrap()
        .modifiers
        .push(modifier(Target::Player, 37));
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -13);
    let expected = query::player_recurring_science(&s.rules, &s.game, a);
    let before = s
        .game
        .players
        .get(a)
        .unwrap()
        .research
        .invested_work(&ResearchKey::Technology(TechnologyId::Pottery));
    resume_and_end(&mut s);
    let after = s
        .game
        .players
        .get(a)
        .unwrap()
        .research
        .invested_work(&ResearchKey::Technology(TechnologyId::Pottery));
    let city_raw = 640 + 640 * 20 / 100;
    let amount = city_raw + city_raw * -13 / 100;
    assert_eq!(after.raw_q8() - before.raw_q8(), amount);
    assert_eq!(expected, (amount * 100 / 256) as i32);
}
#[test]
fn two_city_fractional_science_rounds_once_after_aggregation() {
    let (mut s, city) = fixture();
    let a = PlayerId(0);
    // A second authoritative city with distinct plot and no palace.
    let plot = s
        .game
        .board
        .neighbors(s.game.cities.get(city).unwrap().plot)[0];
    let other = s.game.cities.insert(City {
        owner: a,
        founder: a,
        plot,
        population: 1,
        loyalty: 100,
        hp: 200,
        amenities_bonus: 1,
        ..Default::default()
    });
    s.game.board.get_mut(plot).unwrap().city = Some(other);
    s.game.players.get_mut(a).unwrap().cities.push(other);
    s.execute(
        a,
        Command::SetProduction {
            city: other,
            production: Production::Project(ProjectKind::HarborShipping),
        },
    )
    .unwrap();
    // Two hundredths contribute 5 raw ticks, so both city results are odd.
    for id in [city, other] {
        s.game.cities.get_mut(id).unwrap().modifiers.push(Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::FlatYields(Yields {
                science: 2,
                ..Yields::ZERO
            }),
        });
    }
    let x = 640 + 5;
    let y = 128 + 5;
    let total = x + y;
    let expected = total + total * -50 / 100;
    assert_eq!(
        query::player_recurring_science(&s.rules, &s.game, a),
        (expected * 100 / 256) as i32
    );
    assert_eq!(expected + 1, (x + x * -50 / 100) + (y + y * -50 / 100));
    let before = s
        .game
        .players
        .get(a)
        .unwrap()
        .research
        .invested_work(&ResearchKey::Technology(TechnologyId::Pottery));
    s.execute(a, Command::EndTurn).unwrap();
    s.execute(free_cities(&s.game), Command::EndTurn).unwrap();
    let after = s
        .game
        .players
        .get(a)
        .unwrap()
        .research
        .invested_work(&ResearchKey::Technology(TechnologyId::Pottery));
    assert_eq!(after.raw_q8() - before.raw_q8(), expected);
}
fn founder(s: &mut Simulator, city: CityId, belief: BeliefId) {
    let religion = s.game.world.religions.insert(Religion {
        founder: PlayerId(0),
        name: "Test".into(),
        beliefs: [belief].into(),
        holy_city: Some(city),
    });
    s.game.players.get_mut(PlayerId(0)).unwrap().religion = Some(religion);
    c6_sim::religion::force_majority(&mut s.game, city, religion);
}
#[test]
fn founder_science_freezes_before_new_campus_and_anarchy_suppresses_generated_income() {
    let (mut s, city) = fixture();
    let a = PlayerId(0);
    founder(&mut s, city, BeliefId::Stewardship);
    c6_sim::engine::grant_research(
        &s.rules,
        &mut s.game,
        a,
        &ResearchKey::Technology(TechnologyId::Writing),
        false,
    )
    .unwrap();
    let plot = s
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&p| {
            query::can_place_district(&s.rules, &s.game, city, p, DistrictKind::Campus).is_ok()
        })
        .unwrap();
    complete_on_turn(
        &mut s,
        city,
        Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: Default::default(),
        },
    );
    assert_eq!(
        c6_sim::religion::founder_recurring_yields(&s.rules, &s.game, a).science,
        0
    );
    let expected = query::player_recurring_science(&s.rules, &s.game, a);
    let before = s
        .game
        .players
        .get(a)
        .unwrap()
        .research
        .invested(&ResearchKey::Technology(TechnologyId::Pottery));
    resume_and_end(&mut s);
    assert_eq!(
        s.game
            .players
            .get(a)
            .unwrap()
            .research
            .invested(&ResearchKey::Technology(TechnologyId::Pottery))
            - before,
        expected
    );
    assert_eq!(
        c6_sim::religion::founder_recurring_yields(&s.rules, &s.game, a).science,
        100
    );
    assert_eq!(
        s.game
            .players
            .get(a)
            .unwrap()
            .great_people_points
            .get_class(c6_sim::culture::Class::Scientist),
        None
    );
    s.game.players.get_mut(a).unwrap().government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    assert_eq!(query::player_recurring_science(&s.rules, &s.game, a), 0);
    let before = s
        .game
        .players
        .get(a)
        .unwrap()
        .research
        .invested(&ResearchKey::Technology(TechnologyId::Pottery));
    research::credit_income(&s.rules, &mut s.game, a, ResearchKind::Technology, 900).unwrap();
    assert_eq!(
        s.game
            .players
            .get(a)
            .unwrap()
            .research
            .invested(&ResearchKey::Technology(TechnologyId::Pottery)),
        before
    );
    let rng = s.game.rng.clone();
    assert!(
        research::grant_boost(
            &s.rules,
            &mut s.game,
            a,
            &ResearchKey::Technology(TechnologyId::Construction),
            ResearchKind::Technology
        )
        .unwrap()
    );
    assert!(
        s.game
            .players
            .get(a)
            .unwrap()
            .technologies
            .contains(&TechnologyId::Construction)
    );
    assert_eq!(s.game.rng, rng);
}
#[test]
fn ninu_selects_cheapest_currently_constructible_including_higher_tiers() {
    let (mut s, city) = fixture();
    let a = PlayerId(0);
    let r = Arc::make_mut(&mut s.rules);
    r.buildings
        .get_mut(BuildingKind::Library)
        .unwrap()
        .requirements
        .technology = Some(TechnologyId::FutureTech);
    for (key, cost, prerequisite) in [
        (BuildingKind::Sewer, 300, None),
        (BuildingKind::WaterMill, 200, None),
        (BuildingKind::Granary, 100, Some(BuildingKind::WaterMill)),
    ] {
        r.buildings.insert(
            key.into(),
            BuildingDef {
                district: DistrictKind::Campus,
                cost,
                prerequisite_building: prerequisite.map(Into::into),
                ..Default::default()
            },
        );
    }
    let d = install_district(&mut s, city, DistrictKind::Campus);
    // An installed prerequisite makes the cheaper higher tier constructible now.
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install(BuildingKind::WaterMill);
    let rng = s.game.rng.clone();
    completion(&mut s, city, d, ProductionSource::Production);
    assert!(
        s.game
            .districts
            .get(d)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::Granary)
    );
    assert!(
        !s.game
            .districts
            .get(d)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::Library)
    );
    assert!(
        !s.game
            .districts
            .get(d)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::Sewer)
    );
    assert_eq!(s.game.rng, rng);
    assert!(
        s.game.systems.civilization.players[&a]
            .first_districts
            .contains(&DistrictKind::Campus)
    );
}
#[test]
fn no_candidate_consumes_history_and_pillaged_installed_family_is_preserved() {
    let (mut s, city) = fixture();
    let d = install_district(&mut s, city, DistrictKind::Campus);
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install(BuildingKind::Library);
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Library, true);
    completion(&mut s, city, d, ProductionSource::Production);
    assert_eq!(
        s.game
            .districts
            .get(d)
            .unwrap()
            .buildings
            .status(BuildingKind::Library),
        Some(BuildingStatus::Pillaged)
    );
    assert_eq!(
        s.game
            .districts
            .get(d)
            .unwrap()
            .buildings
            .installed()
            .count(),
        1
    );
    // Losing the first district does not create a delayed grant or reset the history.
    s.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .retain(|id| *id != d);
    let plot = s.game.districts.remove(d).unwrap().plot;
    s.game.board.get_mut(plot).unwrap().district = None;
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert(TechnologyId::Writing);
    let next = install_district(&mut s, city, DistrictKind::Campus);
    completion(&mut s, city, next, ProductionSource::Production);
    assert!(s.game.districts.get(next).unwrap().buildings.is_empty());
}
#[test]
fn palgum_construction_eureka_is_actual_immediate_discovery_and_replays() {
    let (mut s, city) = fixture();
    let a = PlayerId(0);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert(TechnologyId::Irrigation);
    let plot = s.game.cities.get(city).unwrap().plot;
    s.game.board.get_mut(plot).unwrap().river = true;
    assert_eq!(s.rules.buildings[BuildingKind::Palgum].cost, 8000);
    assert_eq!(s.rules.buildings[BuildingKind::Palgum].gold_cost, 32000);
    assert!(
        query::can_produce(
            &s.rules,
            &s.game,
            city,
            &Production::Building(BuildingKind::WaterMill)
        )
        .is_err()
    );
    complete_on_turn(&mut s, city, Production::Building(BuildingKind::Palgum));
    resume_and_end(&mut s);
    assert!(
        s.game
            .players
            .get(a)
            .unwrap()
            .technologies
            .contains(&TechnologyId::Construction)
    );
    assert!(
        s.game
            .players
            .get(a)
            .unwrap()
            .boosted_techs
            .contains(&TechnologyId::Construction)
    );
    assert!(
        !s.game
            .players
            .get(a)
            .unwrap()
            .technologies
            .contains(&TechnologyId::Masonry)
    );
}
#[test]
fn palgum_uses_shared_lake_sources_and_operational_state() {
    let (mut s, city) = fixture();
    let center = s.game.cities.get(city).unwrap().plot;
    let tile = s.game.board.neighbors(center)[0];
    let lake = s
        .game
        .board
        .neighbors(tile)
        .into_iter()
        .find(|&p| p != center && s.game.board.distance(p, center).unwrap() > 1)
        .unwrap();
    // Isolate the water component and its receiving freshwater tile.
    for id in s.game.board.ids().collect::<Vec<_>>() {
        let p = s.game.board.get_mut(id).unwrap();
        if matches!(p.terrain, Terrain::Coast | Terrain::Ocean) {
            p.terrain = Terrain::Grassland;
        }
    }
    s.game.board.get_mut(tile).unwrap().river = false;
    s.game.board.get_mut(lake).unwrap().terrain = Terrain::Coast;
    assert!(c6_sim::geography::has_freshwater(&s.game, tile));
    let d = s.game.cities.get(city).unwrap().districts[0];
    let before = query::worked_plot_yields(&s.rules, &s.game, city, tile).food;
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install(BuildingKind::Palgum);
    assert_eq!(
        query::worked_plot_yields(&s.rules, &s.game, city, tile).food,
        before + 100
    );
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Palgum, true);
    assert_eq!(
        query::worked_plot_yields(&s.rules, &s.game, city, tile).food,
        before
    );
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Palgum, false);
    make_sea_around(&mut s.game, lake, &[center, tile]);
    assert!(!c6_sim::geography::has_freshwater(&s.game, tile));
    assert_eq!(
        query::worked_plot_yields(&s.rules, &s.game, city, tile).food,
        before
    );
}

fn make_sea_around(game: &mut Game, coast: PlotId, keep_land: &[PlotId]) {
    let sea: Vec<_> = game
        .board
        .ids()
        .filter(|&id| {
            id != coast
                && !keep_land.contains(&id)
                && game
                    .board
                    .distance(coast, id)
                    .is_some_and(|distance| distance <= 3)
        })
        .collect();
    assert!(sea.len() >= 9);
    for id in sea {
        game.board.get_mut(id).unwrap().terrain = Terrain::Ocean;
    }
}

fn scientific_city_state(s: &mut Simulator, identity: CityStateIdentity) -> PlayerId {
    use c6_sim::diplomacy::{CityState, CityStateCategory};
    let id = s.game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    s.game.systems.diplomacy.city_states.insert(
        id,
        CityState {
            identity,
            category: CityStateCategory::Scientific,
            quests: Default::default(),
        },
    );
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .envoys
        .insert(id, 3);
    id
}
#[test]
fn kilwa_splits_local_and_empire_science_and_respects_installed_effects() {
    use c6_sim::modifier::{
        CityStateCount, NationalYieldModifier, Operation, RecipientKind, Value,
    };
    use c6_sim::ordinary_content::{self, PolicyEffect, WonderEffect};
    let (mut s, city) = fixture();
    let a = PlayerId(0);
    scientific_city_state(&mut s, CityStateIdentity::Bologna);
    s.game.world.wonders.insert(WonderKind::KilwaKisiwani, city);
    assert_eq!(
        ordinary_content::kilwa_city_yield_percent(&s.rules, &s.game, city).science,
        15
    );
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -50);
    scientific_city_state(&mut s, CityStateIdentity::Hattusa);
    assert_eq!(
        ordinary_content::kilwa_city_yield_percent(&s.rules, &s.game, city).science,
        15
    );
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -35);
    Arc::make_mut(&mut s.rules).policies.insert(
        PolicyKind::Rationalism,
        PolicyDef {
            effects: vec![PolicyEffect::NationalYieldModifier(NationalYieldModifier {
                recipient: RecipientKind::Player,
                count: CityStateCount::Suzerainties,
                operations: vec![Operation::AddPercent(Value::Science(5))],
            })],
            modifiers: vec![c6_sim::modifier::recipient::Modifier::Player(
                c6_sim::modifier::recipient::PlayerModifier::RecurringSciencePercent(
                    c6_sim::modifier::recipient::Adjustment {
                        conditions: vec![],
                        value: 7,
                    },
                ),
            )],
            ..Default::default()
        },
    );
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .policies
        .insert(PolicyKind::Rationalism);
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -18);
    let wonder = Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::KilwaKisiwani)
        .unwrap();
    wonder.modifier_rules.clear();
    wonder.effects = vec![WonderEffect::SuzerainYieldPercent(15)];
    assert_eq!(
        ordinary_content::kilwa_city_yield_percent(&s.rules, &s.game, city).science,
        15
    );
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -18);
    Arc::make_mut(&mut s.rules)
        .wonders
        .get_mut(WonderKind::KilwaKisiwani)
        .unwrap()
        .effects
        .clear();
    assert_eq!(
        ordinary_content::kilwa_city_yield_percent(&s.rules, &s.game, city).science,
        0
    );
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -33);
    s.game.players.get_mut(a).unwrap().policies.clear();
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -50);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .policies
        .insert(PolicyKind::Rationalism);
    s.game.players.get_mut(a).unwrap().government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -50);
    assert_eq!(query::player_recurring_science(&s.rules, &s.game, a), 0);
}
#[test]
fn geneva_alliance_and_corporate_science_share_the_empire_bucket() {
    use c6_sim::diplomacy::{Alliance, AllianceKind};
    let (mut s, _) = fixture();
    let a = PlayerId(0);
    scientific_city_state(&mut s, CityStateIdentity::Geneva);
    let partner = s.game.players.insert(Player {
        alive: true,
        technologies: [TechnologyId::Pottery].into(),
        ..Default::default()
    });
    s.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(a, partner),
        Alliance {
            a,
            b: partner,
            kind: AllianceKind::Research,
            experience: 24000,
            until: 100,
            boost_elapsed: 0,
        },
    );
    s.game.players.get_mut(a).unwrap().government = Some(GovernmentKind::CorporateLibertarianism);
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -35); // -50 +15 +10 -10
    s.game.diplomacy.relation_mut(a, partner).at_war = true;
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, a), -60);
}
#[test]
fn shared_ninu_eligibility_honors_exclusions_replacements_and_placement() {
    for blocked_by in ["exclusion", "research", "river", "replacement"] {
        let (mut s, city) = fixture();
        s.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .technologies
            .insert(TechnologyId::Writing);
        let d = install_district(&mut s, city, DistrictKind::Campus);
        let mut candidate = BuildingDef {
            district: DistrictKind::Campus,
            cost: 1,
            ..Default::default()
        };
        let key = if blocked_by == "river" {
            BuildingKind::Palgum
        } else {
            BuildingKind::Sewer
        };
        if matches!(blocked_by, "exclusion" | "replacement") {
            Arc::make_mut(&mut s.rules).buildings.insert(
                BuildingKind::Granary,
                BuildingDef {
                    district: DistrictKind::Campus,
                    cost: 1,
                    ..Default::default()
                },
            );
            s.game
                .districts
                .get_mut(d)
                .unwrap()
                .buildings
                .install(BuildingKind::Granary);
        }
        match blocked_by {
            "exclusion" => {
                candidate
                    .mutually_exclusive_buildings
                    .push(BuildingKind::Granary);
            }
            "research" => candidate.requirements.civic = Some(CivicId::FutureCivic),
            "river" => {
                candidate
                    .effects
                    .push(c6_sim::ordinary_content::BuildingEffect::RiverRequired);
                let plot = s.game.cities.get(city).unwrap().plot;
                s.game.board.get_mut(plot).unwrap().river = false;
            }
            "replacement" => {
                Arc::make_mut(&mut s.rules).unique_content.buildings.insert(
                    key,
                    civilization::UniqueBuilding {
                        civilization: Some(CivilizationKind::Babylon),
                        leader: None,
                        replaces: Some(BuildingKind::Granary),
                        constructible: true,
                    },
                );
            }
            _ => unreachable!(),
        }
        Arc::make_mut(&mut s.rules)
            .buildings
            .insert(key.into(), candidate);
        completion(&mut s, city, d, ProductionSource::Production);
        assert!(
            !s.game.districts.get(d).unwrap().buildings.is_installed(key),
            "{blocked_by}"
        );
        assert!(
            s.game
                .districts
                .get(d)
                .unwrap()
                .buildings
                .is_installed(BuildingKind::Library),
            "{blocked_by}"
        );
    }
}
#[test]
fn capture_normalizes_palgum_without_consuming_or_rewarding_ninu_history() {
    let (mut s, city) = fixture();
    let a = PlayerId(0);
    let other = s.game.players.insert(Player {
        civilization: Some(PlayerCivilization::Major(CivilizationKind::Rome)),
        leader: Some(LeaderKind::Trajan),
        alive: true,
        ..Default::default()
    });
    let center = s.game.cities.get(city).unwrap().districts[0];
    s.game
        .districts
        .get_mut(center)
        .unwrap()
        .buildings
        .install(BuildingKind::Palgum);
    let d = install_district(&mut s, city, DistrictKind::Campus);
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, city, other).unwrap();
    assert!(
        s.game
            .districts
            .get(center)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::WaterMill)
    );
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, city, a).unwrap();
    let before = s.game.players.get(a).unwrap().unassigned_envoys;
    civ::on_event(
        &s.rules,
        &mut s.game,
        GameEvent::CityCaptured {
            actor: a,
            city,
            previous_owner: other,
        },
    );
    assert!(
        s.game
            .districts
            .get(center)
            .unwrap()
            .building_operational(BuildingKind::Palgum)
    );
    assert!(s.game.districts.get(d).unwrap().buildings.is_empty());
    assert_eq!(s.game.players.get(a).unwrap().unassigned_envoys, before);
    assert!(
        !s.game
            .systems
            .civilization
            .players
            .get(&a)
            .is_some_and(|p| p.first_districts.contains(&DistrictKind::Campus))
    );
    // A later actual first construction remains eligible under this declared profile.
    s.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .retain(|id| *id != d);
    let plot = s.game.districts.remove(d).unwrap().plot;
    s.game.board.get_mut(plot).unwrap().district = None;
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert(TechnologyId::Writing);
    let d = install_district(&mut s, city, DistrictKind::Campus);
    completion(&mut s, city, d, ProductionSource::Production);
    assert!(
        s.game
            .districts
            .get(d)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::Library)
    );
}
#[test]
fn governor_district_purchase_grants_once_without_requiring_building_purchase_price() {
    use c6_sim::engine::Currency;
    let (mut s, city) = fixture();
    let a = PlayerId(0);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert(TechnologyId::Writing);
    s.game.players.get_mut(a).unwrap().governors.push(Governor {
        city: Some(city),
        established_turn: s.game.turn,
        promotions: [
            Promotion::Harbormaster,
            Promotion::TaxCollector,
            Promotion::Contractor,
        ]
        .into(),
        stock_establishment: Some(StockGovernorEstablishment {
            tenure: [(city, GovernorKind::Reyna.establishment())].into(),
            ..Default::default()
        }),
        ..Governor::new(GovernorKind::Reyna)
    });
    s.game.cities.get_mut(city).unwrap().governor = Some(GovernorKind::Reyna);
    s.game.players.get_mut(a).unwrap().gold.set_cents(1_000_000);
    Arc::make_mut(&mut s.rules)
        .buildings
        .get_mut(BuildingKind::Library)
        .unwrap()
        .gold_cost = 0;
    let plot = s
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&p| {
            query::can_place_district(&s.rules, &s.game, city, p, DistrictKind::Campus).is_ok()
        })
        .unwrap();
    let command = Command::Purchase {
        city,
        item: Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: Default::default(),
        },
        currency: Currency::Gold,
    };
    let mut resumed =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    let rng = s.game.rng.clone();
    s.execute(a, command.clone()).unwrap();
    resumed.execute(a, command).unwrap();
    assert_eq!(s.snapshot_json().unwrap(), resumed.snapshot_json().unwrap());
    let d = s.game.board.get(plot).unwrap().district.unwrap();
    assert!(
        s.game
            .districts
            .get(d)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::Library)
    );
    assert!(
        s.game.systems.civilization.players[&a]
            .first_districts
            .contains(&DistrictKind::Campus)
    );
    assert_eq!(s.game.rng, rng);
}
#[test]
fn recurring_extreme_rates_are_widened_and_clamped() {
    let (mut s, _) = fixture();
    let a = PlayerId(0);
    scientific_city_state(&mut s, CityStateIdentity::Geneva);
    s.game.players.get_mut(a).unwrap().modifiers.extend([
        modifier(Target::Player, i32::MAX),
        modifier(Target::Player, i32::MAX),
    ]);
    assert_eq!(
        query::recurring_science_percent(&s.rules, &s.game, a),
        i32::MAX
    );
    assert_eq!(query::apply_recurring_science(i64::MAX, i32::MAX), i32::MAX);
    assert_eq!(query::apply_recurring_science(-1, i32::MAX), 0);
    assert_eq!(query::apply_recurring_science(1000, i32::MIN), 0);
}
#[test]
fn sabum_existing_stats_and_cavalry_consumer_are_preserved() {
    let (mut s, city) = fixture();
    let a = PlayerId(0);
    let plot = s.game.cities.get(city).unwrap().plot;
    let unit = s.game.units.insert(Unit {
        owner: a,
        kind: UnitKind::SabumKibittum,
        plot,
        hp: 100,
        ..Default::default()
    });
    s.game.players.get_mut(a).unwrap().units.push(unit);
    let enemy = s.game.units.insert(Unit {
        owner: a,
        kind: UnitKind::Horseman,
        plot,
        hp: 100,
        ..Default::default()
    });
    s.game.players.get_mut(a).unwrap().units.push(enemy);
    let stats = query::unit_stats(&s.rules, &s.game, unit).unwrap();
    assert_eq!(
        (
            s.rules.units[UnitKind::SabumKibittum].cost,
            stats.melee,
            stats.sight
        ),
        (3500, 17, 3)
    );
    assert_eq!(stats.movement, c6_sim::MovementPoints::from_whole(3));
    let against_cavalry = civ::strength(&s.rules, &s.game, unit, Some(enemy), true, plot);
    s.game.units.get_mut(enemy).unwrap().kind = UnitKind::Warrior;
    assert_eq!(
        against_cavalry - civ::strength(&s.rules, &s.game, unit, Some(enemy), true, plot),
        17
    );
}

#[test]
fn shared_freshwater_lake_housing_distinguishes_inland_lake_from_sea() {
    use c6_sim::query::housing::{HousingSource, WaterHousing, breakdown};
    let (mut s, city) = fixture();
    let center = s.game.cities.get(city).unwrap().plot;
    for id in s.game.board.ids().collect::<Vec<_>>() {
        let p = s.game.board.get_mut(id).unwrap();
        if matches!(p.terrain, Terrain::Coast | Terrain::Ocean) {
            p.terrain = Terrain::Grassland;
        }
    }
    s.game.board.get_mut(center).unwrap().river = false;
    let coast = s.game.board.neighbors(center)[0];
    s.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    assert!(
        breakdown(&s.rules, &s.game, city)
            .contributions
            .iter()
            .any(|c| c.source == HousingSource::Water(WaterHousing::Lake) && c.hundredths == 500)
    );
    make_sea_around(&mut s.game, coast, &[center]);
    assert!(
        breakdown(&s.rules, &s.game, city)
            .contributions
            .iter()
            .any(|c| c.source == HousingSource::Water(WaterHousing::Coast) && c.hundredths == 300)
    );
}
#[test]
fn cross_cultural_dialogue_is_included_in_the_recurring_preview_and_credit() {
    let (mut s, city) = fixture();
    let a = PlayerId(0);
    founder(&mut s, city, BeliefId::CrossCulturalDialogue);
    let authored_city = s.game.cities.get_mut(city).unwrap();
    let old_population = authored_city.population;
    authored_city.workforce.as_mut().unwrap().unassigned += 4 - old_population;
    authored_city.population = 4;
    c6_sim::religion::on_population_changed(&mut s.game, city, old_population);
    assert_eq!(
        c6_sim::religion::founder_recurring_yields(&s.rules, &s.game, a).science,
        100
    );
    let local = query::city_yields(&s.rules, &s.game, city).science;
    let expected = query::player_recurring_science(&s.rules, &s.game, a);
    assert_eq!(expected, (local + 100) / 2);
    let before = s
        .game
        .players
        .get(a)
        .unwrap()
        .research
        .invested(&ResearchKey::Technology(TechnologyId::Pottery));
    resume_and_end(&mut s);
    assert_eq!(
        s.game
            .players
            .get(a)
            .unwrap()
            .research
            .invested(&ResearchKey::Technology(TechnologyId::Pottery))
            - before,
        expected
    );
}

#[test]
fn kupe_pre_founding_science_uses_the_recurring_empire_stage() {
    let mut r = Ruleset::stock();
    r.technologies
        .get_mut(&ResearchKey::Technology(TechnologyId::Pottery))
        .unwrap()
        .cost = 1_000_000;
    r.civics
        .get_mut(&ResearchKey::Civic(CivicId::CodeOfLaws))
        .unwrap()
        .cost = 1_000_000;
    let g = setup::new_game_with_roster(
        &r,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &[civilization::CivilizationSelection {
            civilization: CivilizationKind::Maori,
            leader: LeaderKind::Kupe,
        }],
    )
    .unwrap();
    let mut s = Simulator::new(Arc::new(r), g).unwrap();
    let a = PlayerId(0);
    s.execute(
        a,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .modifiers
        .push(modifier(Target::Player, 25));
    assert!(s.game.players.get(a).unwrap().cities.is_empty());
    assert_eq!(query::player_recurring_science(&s.rules, &s.game, a), 250);
    let track = &s.game.players.get(a).unwrap().research;
    let before = track
        .invested_work(&ResearchKey::Technology(TechnologyId::Pottery))
        .raw_q8()
        + track.overflow.raw_q8();
    resume_and_end(&mut s);
    let track = &s.game.players.get(a).unwrap().research;
    assert_eq!(
        track
            .invested_work(&ResearchKey::Technology(TechnologyId::Pottery))
            .raw_q8()
            + track.overflow.raw_q8()
            - before,
        640
    );
}

fn normalize_water_fixture(s: &mut Simulator) {
    for id in s.game.board.ids().collect::<Vec<_>>() {
        let p = s.game.board.get_mut(id).unwrap();
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.river = false;
    }
}
#[test]
fn oasis_self_and_adjacency_supply_palgum_food_and_housing() {
    use c6_sim::query::housing::{HousingSource, WaterHousing, breakdown};
    let (mut s, city) = fixture();
    normalize_water_fixture(&mut s);
    let center = s.game.cities.get(city).unwrap().plot;
    let oasis = s.game.board.neighbors(center)[0];
    s.game.board.get_mut(oasis).unwrap().feature = Some(Feature::Oasis);
    let d = s.game.cities.get(city).unwrap().districts[0];
    assert!(c6_sim::geography::has_freshwater(&s.game, center));
    assert!(c6_sim::geography::has_freshwater(&s.game, oasis));
    assert!(!c6_sim::geography::freshwater(&s.game, center));
    assert!(
        breakdown(&s.rules, &s.game, city)
            .contributions
            .iter()
            .any(|c| {
                c.source == HousingSource::Water(WaterHousing::Oasis) && c.hundredths == 500
            })
    );
    let before =
        [center, oasis].map(|p| query::worked_plot_yields(&s.rules, &s.game, city, p).food);
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install(BuildingKind::Palgum);
    for (plot, raw) in [center, oasis].into_iter().zip(before) {
        assert_eq!(
            query::worked_plot_yields(&s.rules, &s.game, city, plot).food,
            raw + 100
        );
    }
    s.game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Palgum, true);
    for (plot, raw) in [center, oasis].into_iter().zip(before) {
        assert_eq!(
            query::worked_plot_yields(&s.rules, &s.game, city, plot).food,
            raw
        );
    }
}

#[test]
fn new_lake_and_oasis_housing_sources_do_not_bypass_mayab() {
    use c6_sim::query::housing::{HousingSource, breakdown};
    use civilization::traits::Trait;
    for oasis in [false, true] {
        let (mut s, city) = fixture();
        normalize_water_fixture(&mut s);
        let center = s.game.cities.get(city).unwrap().plot;
        let source = s.game.board.neighbors(center)[0];
        if oasis {
            s.game.board.get_mut(source).unwrap().feature = Some(Feature::Oasis);
        } else {
            s.game.board.get_mut(source).unwrap().terrain = Terrain::Coast;
        }
        s.game.players.get_mut(PlayerId(0)).unwrap().civilization =
            Some(PlayerCivilization::Major(CivilizationKind::Maya));
        s.game.players.get_mut(PlayerId(0)).unwrap().leader = Some(LeaderKind::LadySixSky);
        assert!(
            breakdown(&s.rules, &s.game, city)
                .contributions
                .iter()
                .any(|c| {
                    c.source == HousingSource::CivilizationTrait(Trait::Mayab)
                        && c.hundredths == -300
                })
        );
    }
}
