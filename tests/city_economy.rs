use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::BuildingKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::religion::BeliefId;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    city_economy::{self as economy, BorderCulture, Command, FoodBank, HappinessLevel},
    diplomacy::loyalty_breakdown,
    engine::{Command as EngineCommand, Simulator},
    hex::Board,
    ids::*,
    model::*,
    modifier::{Condition, Effect, Modifier, Target, YieldChannel},
    query,
    research::{self, ResearchKind},
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
    yields::Yields,
};
use std::{collections::BTreeSet, sync::Arc};

#[path = "support/owner_activation.rs"]
mod owner_activation;

fn fixture() -> (Ruleset, Game, PlayerId, CityId) {
    fixture_at_speed(GameSpeed::Standard)
}

fn fixture_at_speed(speed: GameSpeed) -> (Ruleset, Game, PlayerId, CityId) {
    settle_fixture(speed, None)
}

fn settle_fixture(
    speed: GameSpeed,
    deposit: Option<ResourceKind>,
) -> (Ruleset, Game, PlayerId, CityId) {
    let rules = Ruleset::stock();
    let game = new_game(
        &rules,
        GameConfig {
            game_speed: speed,
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|c| matches!(c, EngineCommand::FoundCity { .. }))
        .unwrap();
    if let Some(deposit) = deposit {
        let EngineCommand::FoundCity { settler, .. } = found else {
            unreachable!();
        };
        let center = sim.game.units.get(settler).unwrap().plot;
        sim.game.board.get_mut(center).unwrap().resource = Some(deposit);
    }
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    (rules, sim.game, actor, city)
}

fn prepare_opening_research(
    sim: &mut Simulator,
    actor: PlayerId,
    kind: ResearchKind,
    key: &ResearchKey,
) {
    let prerequisites = kind.definitions(&sim.rules)[key].prerequisites.clone();
    let p = sim.game.players.get_mut(actor).unwrap();
    let command = match kind {
        ResearchKind::Technology => {
            p.technologies.extend(
                prerequisites
                    .into_iter()
                    .filter_map(ResearchKey::technology),
            );
            EngineCommand::ChooseResearch {
                technology: key.technology().unwrap(),
            }
        }
        ResearchKind::Civic => {
            p.civics
                .extend(prerequisites.into_iter().filter_map(ResearchKey::civic));
            p.civics.insert(CivicId::CodeOfLaws);
            sim.execute(
                actor,
                EngineCommand::SetPolicies {
                    policies: vec![PolicyKind::Discipline, PolicyKind::UrbanPlanning],
                },
            )
            .unwrap();
            EngineCommand::ChooseCivic {
                civic: key.civic().unwrap(),
            }
        }
    };
    sim.execute(actor, command).unwrap();
    let remaining = research::remaining_cost(&sim.rules, &sim.game, actor, kind, key).unwrap();
    assert!(remaining > 1);
    research::credit_income(&sim.rules, &mut sim.game, actor, kind, remaining - 1).unwrap();
}

fn working_plot(game: &Game, city: CityId) -> PlotId {
    let center = game.cities.get(city).unwrap().plot;
    query::workable_plots(game, city)
        .into_iter()
        .find(|&plot| {
            plot != center
                && query::is_passable_land(game.board.get(plot).unwrap())
                && !game.units.iter().any(|(_, unit)| unit.plot == plot)
        })
        .unwrap()
}

fn lock_improvement(
    sim: &mut Simulator,
    actor: PlayerId,
    city: CityId,
    kind: ImprovementKind,
    terrain: Terrain,
) -> PlotId {
    let plot = working_plot(&sim.game, city);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.terrain = terrain;
    tile.feature = None;
    tile.resource = None;
    tile.improvement = Some(Improvement {
        kind,
        pillaged: false,
    });
    sim.execute(
        actor,
        EngineCommand::System(SystemCommand::CityEconomy(Command::LockTile {
            city,
            plot,
            locked: true,
        })),
    )
    .unwrap();
    plot
}

fn set_production(sim: &mut Simulator, actor: PlayerId, city: CityId, production: Production) {
    sim.execute(actor, EngineCommand::SetProduction { city, production })
        .unwrap();
}

#[test]
fn opening_apprenticeship_increases_current_production() {
    let (rules, mut game, actor, city) = fixture();
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Pottery);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    lock_improvement(
        &mut sim,
        actor,
        city,
        ImprovementKind::Mine,
        Terrain::Grassland,
    );
    let item = Production::Building(BuildingKind::Granary);
    set_production(&mut sim, actor, city, item.clone());
    prepare_opening_research(
        &mut sim,
        actor,
        ResearchKind::Technology,
        &ResearchKey::Technology(TechnologyId::Apprenticeship),
    );
    let before = query::city_yields(&sim.rules, &sim.game, city).production;

    owner_activation::next_activation(&mut sim, actor);

    assert!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .technologies
            .contains(&TechnologyId::Apprenticeship)
    );
    assert_eq!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&item),
        before + 100
    );
}

#[test]
fn opening_cartography_increases_current_gold() {
    let (rules, game, actor, city) = fixture();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    lock_improvement(
        &mut sim,
        actor,
        city,
        ImprovementKind::FishingBoats,
        Terrain::Coast,
    );
    set_production(
        &mut sim,
        actor,
        city,
        Production::Unit(UnitKind::Warrior.into()),
    );
    prepare_opening_research(
        &mut sim,
        actor,
        ResearchKind::Technology,
        &ResearchKey::Technology(TechnologyId::Cartography),
    );
    let before = query::city_yields(&sim.rules, &sim.game, city).gold;
    let opening_gold = sim.game.players.get(actor).unwrap().gold.cents();
    let upkeep = c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &sim.game, actor);

    owner_activation::next_activation(&mut sim, actor);

    let p = sim.game.players.get(actor).unwrap();
    assert!(p.technologies.contains(&TechnologyId::Cartography));
    assert_eq!(p.gold.cents() - opening_gold, before + 200 - upkeep);
}

#[test]
fn opening_feudalism_increases_current_faith_after_gold() {
    let (rules, mut game, actor, city) = fixture();
    let p = game.players.get_mut(actor).unwrap();
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::India));
    p.leader = Some(LeaderKind::Gandhi);
    game.cities.get_mut(city).unwrap().modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::HasCivic(CivicId::Feudalism),
        effect: Effect::FlatYields(Yields {
            gold: 100,
            ..Yields::ZERO
        }),
    });
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    lock_improvement(
        &mut sim,
        actor,
        city,
        ImprovementKind::Stepwell,
        Terrain::Grassland,
    );
    set_production(
        &mut sim,
        actor,
        city,
        Production::Unit(UnitKind::Warrior.into()),
    );
    prepare_opening_research(
        &mut sim,
        actor,
        ResearchKind::Civic,
        &ResearchKey::Civic(CivicId::Feudalism),
    );
    let p = sim.game.players.get(actor).unwrap();
    let (opening_gold, opening_faith) = (p.gold.cents(), p.faith.hundredths());
    let before = query::city_yields(&sim.rules, &sim.game, city);
    let upkeep = c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &sim.game, actor);

    owner_activation::next_activation(&mut sim, actor);

    let p = sim.game.players.get(actor).unwrap();
    assert!(p.civics.contains(&CivicId::Feudalism));
    assert_eq!(p.gold.cents() - opening_gold, before.gold - upkeep);
    assert_eq!(p.faith.hundredths() - opening_faith, before.faith + 100);
}

#[test]
fn completed_monument_supplies_only_border_culture_in_its_first_activation() {
    let (rules, mut game, actor, city) = fixture();
    let center = game.cities.get(city).unwrap().districts[0];
    game.districts
        .get_mut(center)
        .unwrap()
        .buildings
        .remove(BuildingKind::Monument);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let item = Production::Building(BuildingKind::Monument);
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    set_production(&mut sim, actor, city, item);
    c6_sim::production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    let culture = query::city_yields(&sim.rules, &sim.game, city).culture;
    let civic = sim.game.players.get(actor).unwrap().civic_research.clone();
    let threshold = economy::border_culture_threshold_for_game(&sim.game, 0);
    let state = sim
        .game
        .systems
        .city_economy
        .cities
        .entry(city)
        .or_default();
    state.border_culture = BorderCulture::from_hundredths(threshold - culture - 1);
    assert_eq!(state.culture_tiles, 0);

    owner_activation::next_activation(&mut sim, actor);

    let state = &sim.game.systems.city_economy.cities[&city];
    assert!(
        sim.game
            .districts
            .get(center)
            .unwrap()
            .buildings
            .is_installed(BuildingKind::Monument)
    );
    assert_eq!(state.culture_tiles, 1);
    let track = &sim.game.players.get(actor).unwrap().civic_research;
    assert_eq!(
        track.invested(&ResearchKey::Civic(CivicId::CodeOfLaws))
            - civic.invested(&ResearchKey::Civic(CivicId::CodeOfLaws)),
        culture
    );
}

#[test]
fn completed_shrine_supplies_faith_and_costs_gold_from_the_following_activation() {
    let (rules, mut game, actor, city) = fixture();
    let p = game.players.get_mut(actor).unwrap();
    p.technologies.insert(TechnologyId::Astrology);
    p.research
        .investments
        .remove(&ResearchKey::Technology(TechnologyId::Astrology));
    let plot = working_plot(&game, city);
    let district = game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::HolySite,
        ..District::default()
    });
    game.board.get_mut(plot).unwrap().district = Some(district);
    game.cities.get_mut(city).unwrap().districts.push(district);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let item = Production::Building(BuildingKind::Shrine);
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    set_production(&mut sim, actor, city, item);
    c6_sim::production::add(&sim.rules, &mut sim.game, city, cost).unwrap();

    let district_upkeep = sim.rules.districts[DistrictKind::HolySite].maintenance;
    let shrine_upkeep = sim.rules.buildings[BuildingKind::Shrine].maintenance;
    let shrine_faith = sim.rules.buildings[BuildingKind::Shrine].yields.faith;
    assert!(shrine_upkeep > 0 && shrine_faith > 0);
    for already_complete in [false, true] {
        let building = &sim.game.districts.get(district).unwrap().buildings;
        assert_eq!(
            building.is_installed(BuildingKind::Shrine),
            already_complete
        );
        let expected_upkeep = district_upkeep + if already_complete { shrine_upkeep } else { 0 };
        let before = query::city_yields(&sim.rules, &sim.game, city);
        if already_complete {
            assert!(before.faith >= shrine_faith);
        }
        let p = sim.game.players.get(actor).unwrap();
        let (opening_gold, opening_faith) = (p.gold.cents(), p.faith.hundredths());
        let unit_upkeep =
            c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &sim.game, actor);

        owner_activation::next_activation(&mut sim, actor);

        let p = sim.game.players.get(actor).unwrap();
        assert!(
            sim.game
                .districts
                .get(district)
                .unwrap()
                .buildings
                .is_installed(BuildingKind::Shrine)
        );
        assert_eq!(
            p.gold.cents() - opening_gold,
            before.gold - unit_upkeep - expected_upkeep
        );
        assert_eq!(p.faith.hundredths() - opening_faith, before.faith);
    }
}

#[test]
fn cultural_expansion_uses_saved_speed_and_unscaled_turn_income() {
    let choose_research = |sim: &mut Simulator, player| {
        sim.execute(
            player,
            EngineCommand::ChooseResearch {
                technology: TechnologyId::Pottery,
            },
        )
        .unwrap();
    };
    for (speed, first, next) in [
        (GameSpeed::Online, 500, 1000),
        (GameSpeed::Quick, 600, 1300),
        (GameSpeed::Standard, 1000, 2000),
        (GameSpeed::Epic, 1500, 3000),
        (GameSpeed::Marathon, 3000, 6000),
    ] {
        let (rules, mut game, actor, city) = fixture_at_speed(speed);
        game.cities.get_mut(city).unwrap().housing_bonus = -20;
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        choose_research(&mut sim, actor);
        sim.execute(
            actor,
            EngineCommand::SetProduction {
                city,
                production: Production::Unit(UnitKind::Warrior.into()),
            },
        )
        .unwrap();
        assert_eq!(
            economy::border_culture_threshold_for_game(&sim.game, 0),
            first
        );
        assert_eq!(
            economy::border_culture_threshold_for_game(&sim.game, 1),
            next
        );
        let next_raw = BorderCulture::from_hundredths(next).raw_q8();
        // The Palace, one resident, and Teddy Roosevelt's worked tile credit 1, 0.3, and 2 Culture.
        let credit = 844;
        let state = sim
            .game
            .systems
            .city_economy
            .cities
            .entry(city)
            .or_default();
        state.culture_tiles = 1;
        state.border_culture = BorderCulture::from_raw_q8(next_raw - credit - 1);
        let territory = sim.game.cities.get(city).unwrap().territory.clone();
        owner_activation::next_activation(&mut sim, actor);
        let state = &sim.game.systems.city_economy.cities[&city];
        assert_eq!(state.border_culture.raw_q8(), next_raw - 1);
        assert_eq!(state.culture_tiles, 1);
        assert_eq!(sim.game.cities.get(city).unwrap().territory, territory);

        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        assert_eq!(
            sim.game.systems.city_economy.cities[&city]
                .border_culture
                .raw_q8(),
            next_raw - 1
        );
        let expected = economy::next_border_tile(&sim.rules, &sim.game, city).unwrap();
        // Isolate border spending on the saved turn state: ordinary activation income
        // also advances civic research, so civic purity belongs to advance_borders.
        let mut border_only = sim.game.clone();
        let civic_progress = border_only
            .players
            .get(actor)
            .unwrap()
            .civic_research
            .clone();
        let map_rng = border_only.rng.map.clone();
        let policy_rng = border_only.rng.policy.clone();
        let territory_before_border_spend = border_only.cities.get(city).unwrap().territory.clone();
        let events = economy::advance_borders(&sim.rules, &mut border_only, city, 330);
        assert_eq!(
            events.first(),
            Some(&format!("City {} expanded to plot {}", city.0, expected.0))
        );
        let border_state = &border_only.systems.city_economy.cities[&city];
        assert_eq!(border_state.border_culture.raw_q8(), credit - 1);
        assert_eq!(border_state.culture_tiles, 2);
        assert_eq!(
            border_only.players.get(actor).unwrap().civic_research,
            civic_progress
        );
        assert_eq!(border_only.rng.map, map_rng);
        assert_eq!(border_only.rng.policy, policy_rng);
        assert_eq!(
            border_only
                .cities
                .get(city)
                .unwrap()
                .territory
                .difference(&territory_before_border_spend)
                .copied()
                .collect::<Vec<_>>(),
            vec![expected]
        );
        assert_eq!(border_only.board.get(expected).unwrap().owner, Some(actor));
        let border_snapshot = serde_json::to_string(&border_only).unwrap();
        let restored_border: Game = serde_json::from_str(&border_snapshot).unwrap();
        assert_eq!(
            restored_border.systems.city_economy.cities[&city].border_culture,
            border_state.border_culture
        );
        assert_eq!(
            restored_border.systems.city_economy.cities[&city].culture_tiles,
            border_state.culture_tiles
        );
        assert_eq!(
            restored_border.systems.city_economy.cities[&city].next_border_tile,
            border_state.next_border_tile
        );
        economy::validate_state(&sim.rules, &restored_border).unwrap();

        owner_activation::next_activation(&mut sim, actor);
        let state = &sim.game.systems.city_economy.cities[&city];
        assert_eq!(state.border_culture.raw_q8(), credit - 1);
        assert_eq!(state.culture_tiles, 2);
        let new_territory = &sim.game.cities.get(city).unwrap().territory;
        assert_eq!(
            new_territory
                .difference(&territory)
                .copied()
                .collect::<Vec<_>>(),
            vec![expected]
        );
        assert_eq!(sim.game.board.get(expected).unwrap().owner, Some(actor));
    }
}

#[test]
fn blocked_cultural_expansion_spends_without_a_tile_counter_or_rng_change() {
    let (rules, mut game, actor, city) = fixture();
    economy::advance_borders(&rules, &mut game, city, 0);
    let stale = economy::next_border_tile(&rules, &game, city).unwrap();
    for id in game.board.ids().collect::<Vec<_>>() {
        let tile = game.board.get_mut(id).unwrap();
        if tile.owner.is_none() {
            tile.owner = Some(actor);
        }
    }
    let territory = game.cities.get(city).unwrap().territory.clone();
    let rng = game.rng.clone();
    assert_eq!(economy::next_border_tile(&rules, &game, city), Some(stale));
    assert!(economy::advance_borders(&rules, &mut game, city, 2500).is_empty());
    let state = &game.systems.city_economy.cities[&city];
    assert_eq!(state.border_culture, BorderCulture::from_hundredths(1500));
    assert_eq!(state.culture_tiles, 0);
    assert_eq!(economy::next_border_tile(&rules, &game, city), None);
    assert_eq!(game.cities.get(city).unwrap().territory, territory);
    assert_eq!(game.rng, rng);
}

#[test]
fn legacy_snapshot_restores_border_culture_as_q8() {
    let (rules, mut game, _, city) = fixture();
    economy::advance_borders(&rules, &mut game, city, 101);
    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let exact = "\"border_culture\":{\"raw_q8\":258}";
    assert!(snapshot.contains(exact));
    let legacy = snapshot.replace(exact, "\"border_culture\":101");
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &legacy).unwrap();
    assert_eq!(
        restored.game.systems.city_economy.cities[&city]
            .border_culture
            .raw_q8(),
        258
    );
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
    let next = economy::next_border_tile(&sim.rules, &sim.game, city).unwrap();
    let without_nomination = legacy.replace(&format!(",\"next_border_tile\":{}", next.0), "");
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &without_nomination).unwrap();
    assert_eq!(
        economy::next_border_tile(&restored.rules, &restored.game, city),
        None
    );
}

#[test]
fn negative_border_credit_and_its_modifier_truncate_toward_zero() {
    let (rules, mut game, actor, city) = fixture();
    game.players.get_mut(actor).unwrap().pantheon = Some(BeliefId::ReligiousSettlements);
    let events = economy::advance_borders(&rules, &mut game, city, -225);
    assert!(events.is_empty());
    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let state = &restored.game.systems.city_economy.cities[&city];
    assert_eq!(state.border_culture.raw_q8(), -662);
    assert_eq!(state.culture_tiles, 0);
}

fn fresh_nomination(rules: &Ruleset, game: &Game, city: CityId) -> Option<PlotId> {
    let mut refreshed = game.clone();
    assert!(economy::advance_borders(rules, &mut refreshed, city, 0).is_empty());
    economy::next_border_tile(rules, &refreshed, city)
}

#[test]
fn stock_culture_uses_the_saved_nomination_even_when_the_frontier_changes() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};

    let (rules, mut game, actor, city) = fixture();
    let rival = game.players.ids().find(|&id| id != actor).unwrap();
    let (center, connected, nominated, remaining) = (PlotId(0), PlotId(1), PlotId(2), PlotId(13));
    game.systems.geography = Default::default();
    game.systems.npc.villages.clear();
    game.board = Board::new(
        14,
        10,
        true,
        Plot {
            terrain: Terrain::Grassland,
            owner: Some(rival),
            ..Default::default()
        },
    );
    let state = game.cities.get_mut(city).unwrap();
    state.plot = center;
    state.territory = BTreeSet::from([center, connected]);
    game.board.get_mut(center).unwrap().owner = Some(actor);
    game.board.get_mut(connected).unwrap().owner = Some(actor);
    game.board.get_mut(nominated).unwrap().owner = None;

    let mut expected_rng = game.rng.clone();
    assert_eq!(expected_rng.gameplay.below(1), Some(0));
    assert!(economy::advance_borders(&rules, &mut game, city, 100).is_empty());
    assert_eq!(
        economy::next_border_tile(&rules, &game, city),
        Some(nominated)
    );
    assert_eq!(game.rng, expected_rng);

    game.systems.congress.active.push(Enactment {
        resolution: Resolution::BorderControl,
        side: Side::B,
        target: Target::Player(actor),
        expires: game.turn + 1,
    });
    assert!(economy::advance_borders(&rules, &mut game, city, 900).is_empty());
    assert_eq!(
        economy::next_border_tile(&rules, &game, city),
        Some(nominated)
    );
    assert_eq!(
        game.systems.city_economy.cities[&city]
            .border_culture
            .raw_q8(),
        256
    );
    assert_eq!(game.rng, expected_rng);
    game.systems.congress.active.clear();

    // A new city frontier can leave the old nomination unowned but disconnected.
    game.cities
        .get_mut(city)
        .unwrap()
        .territory
        .remove(&connected);
    game.board.get_mut(connected).unwrap().owner = Some(rival);
    game.board.get_mut(remaining).unwrap().owner = None;
    assert!(!economy::eligible_border_tile(&game, city, nominated, 5));
    assert!(economy::eligible_border_tile(&game, city, remaining, 5));
    assert_eq!(expected_rng.gameplay.below(1), Some(0));
    let events = economy::advance_borders(&rules, &mut game, city, 900);
    assert_eq!(
        events.first(),
        Some(&format!("City {} expanded to plot {}", city.0, nominated.0))
    );
    assert_eq!(
        economy::next_border_tile(&rules, &game, city),
        Some(remaining)
    );
    assert_eq!(game.systems.city_economy.cities[&city].culture_tiles, 1);
    assert_eq!(game.rng, expected_rng);
}

#[test]
fn free_and_barbarian_city_activations_nominate_without_accruing_culture() {
    for kind in [PlayerKind::FreeCities, PlayerKind::Barbarian] {
        let (rules, mut game, actor, city) = fixture();
        game.players.get_mut(actor).unwrap().kind = kind;
        let mut expected_rng = game.rng.clone();
        expected_rng.gameplay.next_u64();
        let territory = game.cities.get(city).unwrap().territory.clone();
        assert!(economy::advance_borders(&rules, &mut game, city, 1000).is_empty());
        let state = &game.systems.city_economy.cities[&city];
        assert_eq!(state.border_culture, BorderCulture::default());
        assert_eq!(state.culture_tiles, 0);
        assert!(economy::next_border_tile(&rules, &game, city).is_some());
        assert_eq!(game.cities.get(city).unwrap().territory, territory);
        assert_eq!(game.rng, expected_rng);
    }
}

#[test]
fn frontier_prefers_nearby_visible_resources_and_resolves_ties_across_wrap() {
    let (rules, mut game, actor, city) = fixture();
    let mut preview_game = game.clone();
    assert!(economy::advance_borders(&rules, &mut preview_game, city, 0).is_empty());
    let preview = economy::next_border_tile(&rules, &preview_game, city).unwrap();
    let preview_rng = preview_game.rng.clone();
    assert_eq!(
        economy::next_border_tile(&rules, &preview_game, city),
        Some(preview)
    );
    assert_eq!(preview_game.rng, preview_rng);
    assert!(economy::advance_borders(&rules, &mut preview_game, city, 100).is_empty());
    let preview_rng = preview_game.rng.clone();
    assert_eq!(
        economy::next_border_tile(&rules, &preview_game, city),
        Some(preview)
    );
    assert_eq!(
        preview_game.systems.city_economy.cities[&city].next_border_tile,
        Some(preview)
    );
    assert_eq!(preview_game.rng, preview_rng);
    let center = PlotId(0);
    let east = PlotId(1);
    let west = PlotId(13);
    let southwest = PlotId(27);
    game.systems.geography = Default::default();
    game.board = Board::new(
        14,
        10,
        true,
        Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        },
    );
    let other = game.players.ids().find(|id| *id != actor).unwrap();
    for tile in &mut game.board.plots {
        tile.owner = Some(other);
    }
    let c = game.cities.get_mut(city).unwrap();
    c.plot = center;
    c.territory = BTreeSet::from([center, east]);
    game.board.get_mut(center).unwrap().owner = Some(actor);
    game.board.get_mut(east).unwrap().owner = None;
    game.board.get_mut(west).unwrap().owner = None;
    let pick = |game: &Game| fresh_nomination(&rules, game, city);

    game.rng.gameplay.state = 2;
    let initial_rng = game.rng.clone();
    let mut expected_rng = initial_rng.clone();
    let expected = [west, east][expected_rng.gameplay.below(2).unwrap() as usize];
    assert_eq!(pick(&game), Some(expected));
    assert_eq!(game.rng, initial_rng);
    let mut tied = game.clone();
    economy::advance_borders(&rules, &mut tied, city, 1000);
    assert_eq!(tied.board.get(expected).unwrap().owner, Some(actor));
    let remaining = if expected == west { east } else { west };
    assert_eq!(
        economy::next_border_tile(&rules, &tied, city),
        Some(remaining)
    );
    assert_eq!(expected_rng.gameplay.below(1), Some(0));
    assert_eq!(tied.rng, expected_rng);

    game.board.get_mut(west).unwrap().resource = Some(ResourceKind::Horses);
    assert_eq!(pick(&game), Some(expected));
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::AnimalHusbandry);
    assert_eq!(pick(&game), Some(west));
    assert_eq!(game.rng, initial_rng);
    let mut unique = game.clone();
    economy::grant_border_tiles(&rules, &mut unique, city, 1);
    assert_eq!(unique.board.get(west).unwrap().owner, Some(actor));
    let mut after_single_draw = initial_rng.clone();
    assert_eq!(after_single_draw.gameplay.below(1), Some(0));
    assert_eq!(unique.rng, after_single_draw);

    let tile = game.board.get_mut(west).unwrap();
    tile.hills = true;
    tile.resource = Some(ResourceKind::Rice);
    tile.district = Some(DistrictId(0));
    assert_eq!(pick(&game), Some(east));
    let tile = game.board.get_mut(west).unwrap();
    tile.district = None;
    tile.resource = None;
    assert_eq!(pick(&game), Some(west));
    game.board.get_mut(southwest).unwrap().owner = None;
    game.board.get_mut(southwest).unwrap().resource = Some(ResourceKind::Rice);
    assert_eq!(pick(&game), Some(southwest));

    let farther_resource = PlotId(12);
    game.cities.get_mut(city).unwrap().territory.insert(west);
    game.board.get_mut(west).unwrap().owner = Some(actor);
    game.board.get_mut(farther_resource).unwrap().owner = None;
    game.board.get_mut(farther_resource).unwrap().resource = Some(ResourceKind::Rice);
    assert!(economy::eligible_border_tile(
        &game,
        city,
        farther_resource,
        5
    ));
    assert_eq!(pick(&game), Some(southwest));

    for tile in &mut game.board.plots {
        tile.owner = Some(other);
    }
    for plot in [center, west, PlotId(12), PlotId(11), PlotId(10)] {
        game.cities.get_mut(city).unwrap().territory.insert(plot);
        game.board.get_mut(plot).unwrap().owner = Some(actor);
    }
    let ring_five = PlotId(9);
    let ring_six = PlotId(8);
    let disconnected = PlotId(3);
    game.cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(PlotId(2));
    for plot in [ring_five, ring_six, disconnected] {
        game.board.get_mut(plot).unwrap().owner = None;
    }
    assert_eq!(game.board.distance(center, ring_five), Some(5));
    assert!(economy::eligible_border_tile(&game, city, ring_five, 5));
    assert!(!economy::eligible_border_tile(&game, city, disconnected, 5));
    assert_eq!(pick(&game), Some(ring_five));
    game.cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(ring_five);
    game.board.get_mut(ring_five).unwrap().owner = Some(actor);
    assert!(economy::eligible_border_tile(&game, city, ring_six, 6));
    assert_eq!(pick(&game), None);
    economy::grant_border_tiles(&rules, &mut game, city, 1);
    assert_eq!(game.rng, initial_rng);
}

#[test]
fn adjacent_natural_wonders_reward_owned_and_unowned_plots_differently() {
    use c6_sim::geography::{NaturalWonder, place_wonder};
    let (rules, mut game, actor, city) = fixture();
    let other = game.players.ids().find(|id| *id != actor).unwrap();
    let (center, east, west, wonder) = (PlotId(0), PlotId(1), PlotId(13), PlotId(2));
    game.systems.geography = Default::default();
    game.board = Board::new(
        14,
        10,
        true,
        Plot {
            terrain: Terrain::Grassland,
            owner: Some(other),
            ..Default::default()
        },
    );
    let c = game.cities.get_mut(city).unwrap();
    c.plot = center;
    c.territory = BTreeSet::from([center]);
    game.board.get_mut(center).unwrap().owner = Some(actor);
    for plot in [east, west, wonder] {
        game.board.get_mut(plot).unwrap().owner = None;
    }
    game.rng.gameplay.state = 2;
    assert_eq!(fresh_nomination(&rules, &game, city), Some(east));
    place_wonder(&mut game, NaturalWonder::FountainOfYouth, [wonder].into()).unwrap();
    game.board.get_mut(wonder).unwrap().owner = Some(other);
    assert_eq!(fresh_nomination(&rules, &game, city), Some(east));

    game.board.get_mut(west).unwrap().hills = true;
    assert_eq!(fresh_nomination(&rules, &game, city), Some(west));
    game.board.get_mut(wonder).unwrap().owner = None;
    assert_eq!(fresh_nomination(&rules, &game, city), Some(east));
}

#[test]
fn purchase_is_explicit_connected_and_insufficient_gold_does_not_mutate() {
    let (rules, mut game, actor, city) = fixture();
    economy::advance_borders(&rules, &mut game, city, 0);
    let nominated = economy::next_border_tile(&rules, &game, city).unwrap();
    let plot = game
        .board
        .ids()
        .find(|&p| p != nominated && economy::eligible_border_tile(&game, city, p, 3))
        .unwrap();
    let command = Command::BuyTile { city, plot };
    game.players.get_mut(actor).unwrap().gold.set_cents(0);
    let before = serde_json::to_string(&game).unwrap();
    assert!(economy::validate(&rules, &game, actor, &command).is_err());
    assert_eq!(
        economy::apply(&rules, &mut game, actor, command.clone()),
        ["rejected city economy command: insufficient gold"]
    );
    assert_eq!(serde_json::to_string(&game).unwrap(), before);
    let cost = economy::tile_purchase_cost(&rules, &game, city, plot).unwrap();
    assert!(cost >= 5000);
    game.players.get_mut(actor).unwrap().gold.set_cents(cost);
    economy::validate(&rules, &game, actor, &command).unwrap();
    economy::apply(&rules, &mut game, actor, command);
    assert_eq!(game.players.get(actor).unwrap().gold.cents(), 0);
    assert!(game.cities.get(city).unwrap().territory.contains(&plot));
    assert_eq!(game.board.get(plot).unwrap().owner, Some(actor));
    assert_eq!(economy::next_border_tile(&rules, &game, city), None);
    assert!(game.board.get(nominated).unwrap().owner.is_none());
    assert!(economy::validate(&rules, &game, actor, &Command::BuyTile { city, plot }).is_err());
    let far = game
        .board
        .ids()
        .find(|p| {
            game.board
                .distance(game.cities.get(city).unwrap().plot, *p)
                .unwrap()
                > 3
        })
        .unwrap();
    assert!(economy::tile_purchase_cost(&rules, &game, city, far).is_none());
}
#[test]
fn amenity_demand_counts_the_first_two_citizens_and_the_palace_supplies_two() {
    let (rules, mut game, actor, city) = fixture();
    assert_eq!(game.cities.get(city).unwrap().population, 1);
    assert_eq!(query::amenities(&rules, &game, city), 1);
    assert_eq!(
        query::happiness(&rules, &game, city),
        HappinessLevel::Content
    );

    for (population, demand) in [(1, 1), (2, 1), (3, 2), (4, 2), (5, 3), (6, 3)] {
        game.cities.get_mut(city).unwrap().population = population;
        game.players.get_mut(actor).unwrap().capital = Some(city);
        assert_eq!(query::amenities(&rules, &game, city), 2 - demand);
        game.players.get_mut(actor).unwrap().capital = None;
        assert_eq!(query::amenities(&rules, &game, city), -demand);
    }
}

#[test]
fn happiness_bands_adjust_non_food_yields_and_positive_surplus_once() {
    use HappinessLevel::*;

    let (rules, mut game, _, city) = fixture();
    let faith = 137;
    let c = game.cities.get_mut(city).unwrap();
    c.housing_bonus = 20;
    c.modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::FlatYields(Yields {
            food: 500,
            faith,
            ..Yields::ZERO
        }),
    });
    let initial_balance = query::amenities(&rules, &game, city);
    assert_eq!(query::happiness(&rules, &game, city), Content);
    let content_yields = query::city_yields(&rules, &game, city);
    let surplus = content_yields.food - 200;
    assert!(surplus > 0);
    // The stock city applies Happiness to native yields before projecting hundredths.
    let to_hundredths = |raw_q8: i32| raw_q8 * 100 / 256;
    let production_q8 = 4 * 256;
    let gold_q8 = 5 * 256;
    let science_q8 = 5 * 256 / 2;
    let culture_q8 = 3 * 256 + 30 * 256 / 100;
    let faith_q8 = faith * 256 / 100;
    for (balance, level, yields_percent, growth_percent, growth_factor_q8) in [
        (-8, Revolt, 60, 0, 0),
        (-7, Revolt, 60, 0, 0),
        (-6, Unrest, 70, 0, 0),
        (-5, Unrest, 70, 0, 0),
        (-4, Unhappy, 80, 70, 180),
        (-3, Unhappy, 80, 70, 180),
        (-2, Displeased, 90, 85, 218),
        (-1, Displeased, 90, 85, 218),
        (0, Content, 100, 100, 256),
        (2, Content, 100, 100, 256),
        (3, Happy, 110, 110, 281),
        (4, Happy, 110, 110, 281),
        (5, Ecstatic, 120, 120, 307),
        (6, Ecstatic, 120, 120, 307),
    ] {
        let c = game.cities.get_mut(city).unwrap();
        c.amenities_bonus = balance - initial_balance;
        c.food = FoodBank::default();
        assert_eq!(query::happiness(&rules, &game, city), level);
        let yields = query::city_yields(&rules, &game, city);
        let with_happiness_bonus =
            |base_q8| to_hundredths(base_q8 + base_q8 * (yields_percent - 100) / 100);
        assert_eq!(
            yields,
            Yields {
                food: content_yields.food,
                production: to_hundredths(production_q8 * yields_percent / 100),
                gold: with_happiness_bonus(gold_q8),
                science: with_happiness_bonus(science_q8),
                culture: with_happiness_bonus(culture_q8),
                faith: with_happiness_bonus(faith_q8),
            },
            "{level:?}"
        );
        assert_eq!(economy::growth_percent(&rules, &game, city), growth_percent);
        assert!(economy::advance_growth(&rules, &mut game, city, yields.food).is_empty());
        assert_eq!(
            game.cities.get(city).unwrap().food.raw_q8(),
            FoodBank::from_hundredths(surplus).raw_q8() * growth_factor_q8 / 256
        );
    }
}

#[test]
fn owner_turn_adds_amenity_and_other_growth_bonuses_before_housing() {
    let (rules, mut game, actor, city) = fixture();
    game.players
        .get_mut(actor)
        .unwrap()
        .governors
        .push(Governor {
            city: Some(city),
            promotions: [Promotion::SurplusLogistics].into(),
            ..Governor::new(GovernorKind::Magnus)
        });
    let balance = query::amenities(&rules, &game, city);
    let food = query::city_yields(&rules, &game, city).food;
    let c = game.cities.get_mut(city).unwrap();
    c.governor = Some(GovernorKind::Magnus);
    c.amenities_bonus += 5 - balance;
    c.housing_bonus += 20;
    c.food = FoodBank::from_hundredths(300);
    c.modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::FlatYields(Yields {
            food: 1065 - food,
            ..Yields::ZERO
        }),
    });

    assert_eq!(
        query::happiness(&rules, &game, city),
        HappinessLevel::Ecstatic
    );
    assert_eq!(c6_sim::diplomacy::growth_percent(&game, city), 20);
    assert_eq!(economy::growth_percent(&rules, &game, city), 140);

    let mut constrained = game.clone();
    let housing = economy::housing_hundredths(&rules, &game, city);
    constrained.cities.get_mut(city).unwrap().housing_bonus -= housing / 100 - 2;
    assert_eq!(economy::growth_percent(&rules, &constrained, city), 70);
    economy::advance_growth(&rules, &mut constrained, city, 1065);
    assert_eq!(constrained.cities.get(city).unwrap().food.raw_q8(), 2316);

    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    for command in [
        EngineCommand::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
        EngineCommand::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    ] {
        sim.execute(actor, command).unwrap();
    }
    assert_eq!(query::city_yields(&sim.rules, &sim.game, city).food, 1065);
    owner_activation::next_activation(&mut sim, actor);
    let c = sim.game.cities.get(city).unwrap();
    assert_eq!(c.population, 2);
    // The independently quantized +20% modifiers give a raw multiplier of 358.
    assert_eq!(c.food.raw_q8(), 24);
}

#[test]
fn arena_amenities_raise_the_happiness_contribution_to_loyalty() {
    let (rules, mut game, _, city) = fixture();
    let plot = query::workable_plots_with_rules(&rules, &game, city)
        .into_iter()
        .find(|plot| *plot != game.cities.get(city).unwrap().plot)
        .unwrap();
    let entertainment = game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::EntertainmentComplex,
        ..District::default()
    });
    game.board.get_mut(plot).unwrap().district = Some(entertainment);
    game.cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(entertainment);
    let balance = query::amenities(&rules, &game, city);
    game.cities.get_mut(city).unwrap().amenities_bonus += 2 - balance;

    assert_eq!(
        query::happiness(&rules, &game, city),
        HappinessLevel::Content
    );
    let before = loyalty_breakdown(&rules, &game, city);
    assert_eq!(before.happiness, 0);

    game.districts
        .get_mut(entertainment)
        .unwrap()
        .buildings
        .install(BuildingKind::Arena);
    assert_eq!(query::happiness(&rules, &game, city), HappinessLevel::Happy);
    let after = loyalty_breakdown(&rules, &game, city);
    assert_eq!(after.happiness, 3);
    assert_eq!(after.total(), before.total() + 3);
}

#[test]
fn food_threshold_and_half_housing_growth_boundaries() {
    assert_eq!(economy::growth_threshold(1), 1500);
    assert_eq!(economy::growth_threshold(2), 2400);
    assert_eq!(economy::growth_threshold(3), 3300);
    let (rules, mut game, actor, city) = fixture();
    game.players.get_mut(actor).unwrap().capital = None;
    let center = game.cities.get(city).unwrap().plot;
    game.board.get_mut(center).unwrap().river = false;
    for plot in game.board.neighbors(center) {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    }
    // Strip inherited housing and amenity sources, keep center only.
    let c = game.cities.get_mut(city).unwrap();
    c.districts.clear();
    c.territory = BTreeSet::from([center]);
    c.modifiers.clear();
    c.housing_bonus = 0;
    c.population = 1;
    c.food = FoodBank::from_raw_q8(15 * 256 - 2);
    c.amenities_bonus = 1;
    assert_eq!(economy::growth_percent(&rules, &game, city), 50);
    economy::advance_growth(&rules, &mut game, city, 202);
    assert_eq!(game.cities.get(city).unwrap().population, 2);
    assert_eq!(game.cities.get(city).unwrap().food, FoodBank::default());
    assert_eq!(economy::growth_percent(&rules, &game, city), 25);
    game.cities.get_mut(city).unwrap().population = 7;
    assert_eq!(economy::growth_percent(&rules, &game, city), 0);
    economy::advance_growth(&rules, &mut game, city, 2000);
    assert_eq!(game.cities.get(city).unwrap().population, 7);
}
#[test]
fn tile_locks_survive_focus_change_and_specialists_consume_citizens() {
    let (rules, mut game, actor, city) = fixture();
    game.cities.get_mut(city).unwrap().population = 2;
    let center = game.cities.get(city).unwrap().plot;
    let tile = c6_sim::query::workable_plots(&game, city)
        .into_iter()
        .find(|p| *p != center)
        .unwrap();
    let command = Command::LockTile {
        city,
        plot: tile,
        locked: true,
    };
    economy::validate(&rules, &game, actor, &command).unwrap();
    economy::apply(&rules, &mut game, actor, command);
    let district_plot = c6_sim::query::workable_plots(&game, city)
        .into_iter()
        .find(|p| *p != center && *p != tile)
        .unwrap();
    let district = game.districts.insert(District {
        fortification: None,
        layout: Default::default(),
        city,
        kind: DistrictKind::Campus,
        plot: district_plot,
        buildings: [BuildingKind::Library].into(),
        pillaged: false,
        naval_access_while_pillaged: false,
        construction: Default::default(),
        construction_cost: 0,
        construction_cost_is_fixed: false,
    });
    game.board.get_mut(district_plot).unwrap().district = Some(district);
    game.cities.get_mut(city).unwrap().districts.push(district);
    let command = Command::AssignSpecialists {
        city,
        district,
        count: 1,
    };
    economy::validate(&rules, &game, actor, &command).unwrap();
    economy::apply(&rules, &mut game, actor, command);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let state_workforce_boosted = |game: &Game| {
        ResearchKind::Civic.boosted(
            game.players.get(actor).unwrap(),
            &ResearchKey::Civic(CivicId::StateWorkforce),
        )
    };
    assert!(!state_workforce_boosted(&sim.game));
    for focus in [
        CitizenFocus::Science,
        CitizenFocus::Science.cycle(YieldChannel::Food),
    ] {
        let command = EngineCommand::SetCitizenFocus { city, focus };
        assert!(sim.player_view().unwrap().allows(&command).unwrap());
        let round = sim.game.turn;
        let report = sim.execute(actor, command).unwrap();
        assert!(report.events.is_empty());
        assert!(report.movement.is_none());
        assert_eq!(report.next_player, Some(actor));
        assert_eq!(report.round, round);
        assert!(!state_workforce_boosted(&sim.game));
        assert_eq!(sim.game.cities.get(city).unwrap().focus, focus);
        assert_eq!(
            sim.game.cities.get(city).unwrap().worked_plots,
            [tile].into()
        );
        let state = &sim.game.systems.city_economy.cities[&city];
        assert_eq!(state.locked_tiles, [tile].into());
        assert_eq!(state.specialists.get(&district), Some(&1));
    }
    let (rules, mut game) = (sim.rules, sim.game);
    assert_eq!(economy::citizen_tiles(&rules, &game, city), vec![tile]);
    assert_eq!(economy::specialist_yields(&rules, &game, city).science, 200);
    let with_specialist = query::city_yields(&rules, &game, city);
    let invalid = Command::AssignSpecialists {
        city,
        district,
        count: 2,
    };
    let before = serde_json::to_vec(&game).unwrap();
    assert!(economy::validate(&rules, &game, actor, &invalid).is_err());
    assert_eq!(
        economy::apply(&rules, &mut game, actor, invalid),
        ["rejected city economy command: invalid district specialist assignment"]
    );
    assert_eq!(serde_json::to_vec(&game).unwrap(), before);
    let command = Command::AssignSpecialists {
        city,
        district,
        count: 0,
    };
    economy::apply(&rules, &mut game, actor, command);
    let tiles = economy::citizen_tiles(&rules, &game, city);
    assert_eq!(tiles.len(), 2);
    assert_eq!(tiles[0], tile);
    assert_eq!(economy::specialist_yields(&rules, &game, city).science, 0);
    let extra_tile = query::worked_plot_yields(&rules, &game, city, tiles[1]);
    let without_specialist = query::city_yields(&rules, &game, city);
    assert_eq!(
        without_specialist.food,
        with_specialist.food + extra_tile.food
    );
    assert_eq!(
        without_specialist.science,
        with_specialist.science + extra_tile.science - 200
    );
}

#[test]
fn borrowed_city_economy_uses_exact_specialists_and_charted_purchase_permissions() {
    let (rules, mut game, actor, city) = fixture_at_speed(GameSpeed::Marathon);
    let district_plot = working_plot(&game, city);
    let district = game.districts.insert(District {
        city,
        kind: DistrictKind::Campus,
        plot: district_plot,
        buildings: [BuildingKind::Library].into(),
        ..District::default()
    });
    game.board.get_mut(district_plot).unwrap().district = Some(district);
    game.cities.get_mut(city).unwrap().districts.push(district);
    economy::assign_citizens(&rules, &mut game, city);
    let competitor = game.players.ids().find(|&id| id != actor).unwrap();
    let known = &game.players.get(actor).unwrap().known_plots;
    let lot = known
        .keys()
        .copied()
        .find(|&plot| economy::eligible_border_tile(&game, city, plot, 3))
        .unwrap();
    let cost = economy::tile_purchase_cost(&rules, &game, city, lot).unwrap();
    game.players.get_mut(actor).unwrap().gold.set_cents(cost);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();

    let order = |command| EngineCommand::System(SystemCommand::CityEconomy(command));
    let buy = order(Command::BuyTile { city, plot: lot });
    let assign = |count| {
        order(Command::AssignSpecialists {
            city,
            district,
            count,
        })
    };
    let clear = order(Command::ClearSpecialistAssignment { city, district });
    let focus = |focus| EngineCommand::SetCitizenFocus { city, focus };
    let plot = working_plot(&sim.game, city);
    let lock = |locked| order(Command::LockTile { city, plot, locked });
    let check = |sim: &Simulator, expected: &[(&EngineCommand, bool)]| {
        let view = sim.player_view().unwrap();
        let options = view.city_economy_options(city);
        let space = view.action_space().unwrap();
        let choices: Vec<_> = space
            .representative_commands()
            .into_iter()
            .filter(|command| {
                matches!(
                    command,
                    EngineCommand::SetCitizenFocus { .. }
                        | EngineCommand::AssignCitizen { .. }
                        | EngineCommand::System(SystemCommand::CityEconomy(_))
                )
            })
            .collect();
        assert_eq!(options, choices);
        for &(command, selected) in expected {
            assert_eq!(view.allows(command).unwrap(), selected, "{command:?}");
            assert_eq!(options.contains(command), selected, "{command:?}");
        }
        assert!(view.city_economy_options(CityId(u32::MAX)).is_empty());
    };
    check(
        &sim,
        &[
            (&buy, true),
            (&assign(0), true),
            (&assign(1), true),
            (&assign(2), false),
            (&clear, false),
            (&focus(CitizenFocus::Balanced), false),
            (&focus(CitizenFocus::Food), true),
        ],
    );
    sim.execute(actor, assign(0)).unwrap();
    check(
        &sim,
        &[(&assign(0), false), (&assign(1), true), (&clear, true)],
    );
    sim.execute(actor, clear.clone()).unwrap();
    check(&sim, &[(&assign(0), true), (&clear, false)]);
    sim.execute(actor, lock(true)).unwrap();
    check(
        &sim,
        &[
            (&assign(0), true),
            (&assign(1), false),
            (&lock(false), true),
        ],
    );
    sim.execute(actor, lock(false)).unwrap();

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(cost - 1);
    check(&sim, &[(&buy, false)]);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.gold.set_cents(cost);
    player.visible.remove(&lot);
    sim.game.board.get_mut(lot).unwrap().owner = Some(competitor);
    check(&sim, &[(&buy, false)]);
    sim.game.board.get_mut(lot).unwrap().owner = None;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .remove(&lot);
    check(&sim, &[(&buy, false)]);

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::CodeOfLaws);
    check(
        &sim,
        &[(&assign(0), false), (&focus(CitizenFocus::Food), false)],
    );
}

fn stock_first_ring(game: &Game, center: PlotId) -> Vec<PlotId> {
    let center = game.board.hex(center).unwrap();
    [5, 0, 1, 2, 3, 4]
        .into_iter()
        .filter_map(|direction| game.board.id_at(center.neighbor(direction)))
        .collect()
}

#[test]
fn food_process_converts_building_production_without_unlocking_worked_tiles() {
    let (mut rules, mut game, actor, city) = fixture();
    let center = game.cities.get(city).unwrap().plot;
    let [hammers, grain, locked] = stock_first_ring(&game, center)[..3].try_into().unwrap();
    let district = game.board.get(center).unwrap().district.unwrap();
    for (plot, terrain) in [
        (center, Terrain::Grassland),
        (hammers, Terrain::Desert),
        (grain, Terrain::Grassland),
        (locked, Terrain::Desert),
    ] {
        *game.board.get_mut(plot).unwrap() = Plot {
            terrain,
            owner: Some(actor),
            ..Default::default()
        };
    }
    let tile = game.board.get_mut(center).unwrap();
    tile.city = Some(city);
    tile.district = Some(district);
    rules.resources.get_mut(ResourceKind::Wheat).unwrap().yields = Yields {
        production: 250,
        ..Yields::ZERO
    };
    game.board.get_mut(hammers).unwrap().resource = Some(ResourceKind::Wheat);
    game.players.get_mut(actor).unwrap().palace_pillaged = true;
    let state = game.cities.get_mut(city).unwrap();
    state.population = 2;
    state.territory = [center, hammers, grain, locked].into();
    state.focus = CitizenFocus::Balanced;
    state.production = Some(Production::Project(ProjectKind::LijiaFood));
    game.systems
        .city_economy
        .cities
        .entry(city)
        .or_default()
        .locked_tiles = [locked].into();
    let amenities = query::amenities(&rules, &game, city);
    game.cities.get_mut(city).unwrap().amenities_bonus -= amenities;

    economy::assign_citizens(&rules, &mut game, city);
    assert!(economy::citizen_tiles(&rules, &game, city).contains(&locked));
    let before = query::city_yields(&rules, &game, city);
    rules
        .buildings
        .get_mut(BuildingKind::Monument)
        .unwrap()
        .yields
        .production = 100;
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install(BuildingKind::Monument);
    economy::assign_citizens(&rules, &mut game, city);
    assert!(economy::citizen_tiles(&rules, &game, city).contains(&locked));
    let yields = query::city_yields(&rules, &game, city);
    assert!(yields.food > before.food);
    assert_eq!(yields.production, 0);
}

#[test]
fn citizen_assignment_and_yields_use_the_city_owners_resource_reveals() {
    let (rules, mut empty, actor, city) = fixture();
    let center = empty.cities.get(city).unwrap().plot;
    let neighbors = stock_first_ring(&empty, center);
    let (first, second) = (neighbors[0], neighbors[1]);
    for plot in [first, second] {
        *empty.board.get_mut(plot).unwrap() = Plot {
            owner: Some(actor),
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    let c = empty.cities.get_mut(city).unwrap();
    c.population = 1;
    c.focus = CitizenFocus::Food;
    c.territory = BTreeSet::from([center, first, second]);

    let other = empty.players.ids().find(|player| *player != actor).unwrap();
    empty
        .players
        .get_mut(other)
        .unwrap()
        .technologies
        .insert(TechnologyId::AnimalHusbandry);
    let mut hidden = empty.clone();
    hidden.board.get_mut(second).unwrap().resource = Some(ResourceKind::Horses);
    for game in [&mut hidden, &mut empty] {
        economy::assign_citizens(&rules, game, city);
        assert_eq!(
            game.cities.get(city).unwrap().worked_plots,
            BTreeSet::from([first])
        );
    }
    let base = query::worked_plot_yields(&rules, &empty, city, second);
    let city_base = query::city_yields(&rules, &empty, city);
    assert_eq!(
        query::worked_plot_yields(&rules, &hidden, city, second),
        base
    );
    assert_eq!(query::city_yields(&rules, &hidden, city), city_base);
    let horses = rules.resources[ResourceKind::Horses].yields;
    assert_eq!(
        query::tile_yields(&rules, &hidden, second) - query::tile_yields(&rules, &empty, second),
        horses
    );

    hidden
        .systems
        .culture
        .people_effects
        .revealed_resources
        .entry(actor)
        .or_default()
        .insert(ResourceKind::Horses);
    economy::assign_citizens(&rules, &mut hidden, city);
    assert_eq!(
        hidden.cities.get(city).unwrap().worked_plots,
        BTreeSet::from([second])
    );
    assert_eq!(
        query::worked_plot_yields(&rules, &hidden, city, second) - base,
        horses
    );
    assert_eq!(
        query::city_yields(&rules, &hidden, city) - city_base,
        horses
    );

    empty.board.get_mut(second).unwrap().resource = Some(ResourceKind::Rice);
    economy::assign_citizens(&rules, &mut empty, city);
    assert_eq!(
        empty.cities.get(city).unwrap().worked_plots,
        BTreeSet::from([second])
    );
    assert_eq!(
        query::city_yields(&rules, &empty, city) - city_base,
        rules.resources[ResourceKind::Rice].yields
    );
}

#[test]
fn settled_iron_adds_city_center_yield_on_bronze_working() {
    let (rules, mut settled, actor, city) =
        settle_fixture(GameSpeed::Standard, Some(ResourceKind::Iron));
    let center = settled.cities.get(city).unwrap().plot;
    assert_eq!(
        settled.board.get(center).unwrap().resource,
        Some(ResourceKind::Iron)
    );
    assert_eq!(settled.board.get(center).unwrap().owner, Some(actor));
    assert!(
        !settled
            .players
            .get(actor)
            .unwrap()
            .technologies
            .contains(&TechnologyId::BronzeWorking)
    );
    let mut empty = settled.clone();
    empty.board.get_mut(center).unwrap().resource = None;
    assert_eq!(
        query::worked_plot_yields(&rules, &settled, city, center),
        query::worked_plot_yields(&rules, &empty, city, center)
    );
    assert_eq!(
        query::city_yields(&rules, &settled, city),
        query::city_yields(&rules, &empty, city)
    );

    for game in [&mut settled, &mut empty] {
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(TechnologyId::BronzeWorking);
    }
    let iron = rules.resources[ResourceKind::Iron].yields;
    assert_eq!(
        query::worked_plot_yields(&rules, &settled, city, center)
            - query::worked_plot_yields(&rules, &empty, city, center),
        iron
    );
    assert_eq!(
        query::city_yields(&rules, &settled, city) - query::city_yields(&rules, &empty, city),
        iron
    );
}

#[test]
fn improvement_housing_counts_halves_and_ignores_pillage() {
    let (rules, mut game, _, city) = fixture();
    let tiles: Vec<_> = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .take(2)
        .collect();
    for p in &tiles {
        game.board.get_mut(*p).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Farm,
            pillaged: false,
        });
    }
    assert_eq!(
        economy::improvement_housing_hundredths(&rules, &game, city),
        100
    );
    game.board
        .get_mut(tiles[0])
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(
        economy::improvement_housing_hundredths(&rules, &game, city),
        50
    );
    assert_eq!(economy::housing_hundredths(&rules, &game, city) % 100, 50);
}

#[test]
fn center_is_automatic_once_and_population_yields_use_fractional_rates() {
    let (rules, mut game, actor, city) = fixture();
    let territory: Vec<_> = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .collect();
    for id in territory {
        let p = game.board.get_mut(id).unwrap();
        p.terrain = Terrain::Desert;
        p.hills = false;
        p.feature = None;
        p.resource = None;
        p.improvement = None;
    }
    let p = game.players.get_mut(actor).unwrap();
    p.civilization = None;
    p.leader = None;
    p.policies.clear();
    p.government = None;
    p.modifiers.clear();
    p.capital = None;
    let c = game.cities.get_mut(city).unwrap();
    c.districts.clear();
    c.modifiers.clear();
    c.worked_plots.insert(c.plot);

    for (population, culture) in [(1, 29), (4, 119), (5, 150), (6, 179), (10, 300), (11, 329)] {
        let c = game.cities.get_mut(city).unwrap();
        c.population = population;
        c.amenities_bonus = population.div_ceil(2) as i32;
        let yields = query::city_yields(&rules, &game, city);
        assert_eq!(yields.food, 200);
        assert_eq!(yields.production, 100);
        assert_eq!(yields.science, population as i32 * 50);
        assert_eq!(yields.culture, culture, "population {population}");
    }

    game.players.get_mut(actor).unwrap().capital = Some(city);
    let capital_yields = query::city_yields(&rules, &game, city);
    assert_eq!(capital_yields.science, 750);
    assert_eq!(capital_yields.culture, 429);
    assert!(
        !economy::citizen_tiles(&rules, &game, city).contains(&game.cities.get(city).unwrap().plot)
    );
}

#[test]
fn specialty_capacity_and_cost_follow_population_and_research() {
    let (rules, mut game, actor, city) = fixture();
    assert_eq!(economy::specialty_district_cap(1), 1);
    assert_eq!(economy::specialty_district_cap(3), 1);
    assert_eq!(economy::specialty_district_cap(4), 2);
    assert_eq!(economy::specialty_district_cap(7), 3);
    game.players.get_mut(actor).unwrap().technologies.clear();
    game.players.get_mut(actor).unwrap().civics.clear();
    c6_sim::district_pricing::refresh(&rules, &mut game, actor);
    let base = economy::district_cost(&rules, &game, city, DistrictKind::Campus).unwrap();
    assert_eq!(base, rules.districts[DistrictKind::Campus].cost);
    game.players.get_mut(actor).unwrap().technologies = rules
        .technologies
        .keys()
        .filter_map(|key| key.technology())
        .collect();
    c6_sim::district_pricing::refresh(&rules, &mut game, actor);
    assert_eq!(
        economy::district_cost(&rules, &game, city, DistrictKind::Campus),
        Some(base * 10)
    );
    assert_eq!(
        economy::district_cost(&rules, &game, city, DistrictKind::CityCenter),
        Some(100)
    );
}

#[test]
fn semantic_pantheon_and_wonder_bonuses_change_their_actual_growth_counters() {
    let (rules, mut game, actor, city) = fixture();
    game.players.get_mut(actor).unwrap().pantheon = Some(BeliefId::ReligiousSettlements);
    let state = game.systems.city_economy.cities.entry(city).or_default();
    state.border_culture = BorderCulture::from_hundredths(800);
    economy::advance_borders(&rules, &mut game, city, 225);
    let state = &game.systems.city_economy.cities[&city];
    assert_eq!(state.border_culture.raw_q8(), 150);
    assert_eq!(state.culture_tiles, 1);
    game.players.get_mut(actor).unwrap().pantheon = None;
    game.cities.get_mut(city).unwrap().housing_bonus = 20;
    let base = economy::growth_percent(&rules, &game, city);
    game.players.get_mut(actor).unwrap().pantheon = Some(BeliefId::FertilityRites);
    assert_eq!(
        economy::growth_percent(&rules, &game, city),
        base * 110 / 100
    );
    game.world.wonders.insert(WonderKind::HangingGardens, city);
    assert_eq!(
        economy::growth_percent(&rules, &game, city),
        base * 125 / 100
    );
}

#[test]
fn starvation_and_growth_modifiers_do_not_scale_with_speed() {
    let (rules, mut original, _, city) = fixture();
    let c = original.cities.get_mut(city).unwrap();
    c.population = 3;
    c.food = FoodBank::from_raw_q8(2);
    let expected_percent = economy::growth_percent(&rules, &original, city);
    for speed in [0, 50, 67, 100, 150, 300] {
        let mut game = original.clone();
        game.systems.environment.speed_percent = speed;
        assert_eq!(
            economy::growth_percent(&rules, &game, city),
            expected_percent
        );
        economy::advance_growth(&rules, &mut game, city, 598);
        assert_eq!(game.cities.get(city).unwrap().population, 2);
        let threshold = economy::growth_threshold_for_game(&game, 2);
        assert_eq!(
            game.cities.get(city).unwrap().food.raw_q8(),
            FoodBank::from_hundredths(threshold).raw_q8() - 6
        );
    }
}

#[test]
fn growth_quantizes_amenities_housing_and_loyalty_before_crediting_surplus() {
    let (rules, mut game, _, city) = fixture();
    let housing = economy::housing_hundredths(&rules, &game, city);
    let amenities = query::amenities(&rules, &game, city);
    let c = game.cities.get_mut(city).unwrap();
    c.housing_bonus += 2 - housing.div_euclid(100);
    c.amenities_bonus += 3 - amenities;
    c.loyalty = 51;
    economy::advance_growth(&rules, &mut game, city, 600);
    assert_eq!(game.cities.get(city).unwrap().food.raw_q8(), 420);
}

#[test]
fn growth_quantizes_other_sources_separately_and_can_grow_during_unrest() {
    let (rules, mut game, actor, city) = fixture();
    let amenities = query::amenities(&rules, &game, city);
    let c = game.cities.get_mut(city).unwrap();
    c.amenities_bonus += -5 - amenities;
    c.housing_bonus = 10;
    game.world.start_era = c6_sim::setup::StartEra::Classical;
    game.players.get_mut(actor).unwrap().pantheon = Some(BeliefId::FertilityRites);
    economy::advance_growth(&rules, &mut game, city, 300);
    // The two +10% sources contribute 25 raw each, after Unrest removes the base rate.
    assert_eq!(game.cities.get(city).unwrap().food.raw_q8(), 50);
}
