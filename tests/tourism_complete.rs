use c6_sim::model::BuildingKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    culture::{self, ArtKind, Slot, Work, WorkKind},
    hex::{Board, Hex},
    ids::*,
    model::*,
    query,
    rock_bands::{self},
    rules::Ruleset,
    setup::{GameConfig, new_game},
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
    building: c6_sim::culture::SlotOwner,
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
            owner: building,
            index,
        }
        .into(),
    }
}
fn district(
    g: &mut Game,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
    buildings: &[BuildingKind],
) {
    let id = g.districts.insert(District {
        city,
        kind,
        plot,
        buildings: buildings.iter().copied().collect(),
        ..District::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(id);
    g.cities.get_mut(city).unwrap().territory.insert(plot);
    let owner = g.cities.get(city).unwrap().owner;
    let p = g.board.get_mut(plot).unwrap();
    p.owner = Some(owner);
    p.district = Some(id);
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
fn heritage_organization_adds_unthemed_base_to_themed_relics() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target, WorkType};

    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    game.players.get_mut(actor).unwrap().leader = Some(LeaderKind::Kristina);
    let wonder = WonderKind::StBasilsCathedral;
    game.world.wonders.insert(wonder, city);
    for index in 0..3 {
        game.systems.culture.works.push(work(
            city,
            wonder.into(),
            index,
            WorkKind::Relic,
            "relic",
            actor,
        ));
    }
    assert!(culture::themed(&game, city, wonder.into()));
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
fn art_theming_categories_creators_and_cooldown() {
    let (r, mut g, c, _) = fixture();
    let p = PlotId(102);
    district(
        &mut g,
        c,
        DistrictKind::TheaterSquare,
        p,
        &[BuildingKind::ArtMuseum],
    );
    for (i, creator) in ["a", "b", "c"].iter().enumerate() {
        g.systems.culture.works.push(work(
            c,
            BuildingKind::ArtMuseum.into(),
            i as u8,
            WorkKind::Art(ArtKind::Landscape),
            creator,
            PlayerId(0),
        ));
    }
    assert!(culture::themed(&g, c, BuildingKind::ArtMuseum.into()));
    assert_eq!(culture::city_yields(&r, &g, c).culture, 1800);
    assert_eq!(culture::tourism(&r, &g, PlayerId(0)), 1200);
    g.systems.culture.work_created_turn.insert(0, g.turn);
    assert!(!culture::work_move_allowed(&g, 0));
    g.turn += 10;
    assert!(culture::work_move_allowed(&g, 0));
    g.systems.culture.works[1].creator = "a".into();
    assert!(!culture::themed(&g, c, BuildingKind::ArtMuseum.into()));
}
#[test]
fn city_policy_art_tourism_checks_the_current_host_city() {
    use c6_sim::modifier::recipient::{CityCondition, CityModifier, Modifier};
    use c6_sim::ordinary_content::CityCondition::PopulationAtLeast;

    let (mut rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    let museum = BuildingKind::ArtMuseum;
    district(
        &mut game,
        city,
        DistrictKind::TheaterSquare,
        PlotId(102),
        &[museum],
    );
    game.systems.culture.works.push(work(
        city,
        museum.into(),
        0,
        WorkKind::Art(ArtKind::Landscape),
        "fixture",
        actor,
    ));
    configuration_fixture::neutral_government(&mut rules, &mut game, actor, [0, 1, 0, 0]);
    let player = game.players.get_mut(actor).unwrap();
    player.civics.insert(CivicId::CulturalHeritage);
    player.policies.insert(PolicyKind::HeritageTourism);

    let tourism = |rules: &Ruleset, game: &Game| {
        culture::tourism_sources_in_city(rules, game, actor, city).secular
    };
    assert_eq!(tourism(&rules, &game), 400);

    let [Modifier::City(CityModifier::TourismPercent { adjustment, .. })] = rules
        .policies
        .get_mut(PolicyKind::HeritageTourism)
        .unwrap()
        .modifiers
        .as_mut_slice()
    else {
        panic!("expected a City Tourism modifier");
    };
    adjustment
        .conditions
        .push(CityCondition::City(PopulationAtLeast(6)));
    assert_eq!(tourism(&rules, &game), 200);
    game.cities.get_mut(city).unwrap().population = 6;
    assert_eq!(tourism(&rules, &game), 400);
}

#[test]
fn art_museum_yields_use_physical_slot_order_and_live_theming() {
    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    let museum = BuildingKind::ArtMuseum;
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
            .push(work(city, museum.into(), slot, kind, creator, actor));
    }
    let yields = |game: &Game| {
        (
            culture::city_yields(&rules, game, city).culture,
            culture::tourism_sources_in_city(&rules, game, actor, city).secular,
            culture::tourism_sources(&rules, game, actor).secular,
        )
    };
    assert!(!culture::themed(&game, city, museum.into()));
    assert_eq!(yields(&game), (700, 700, 700));

    let leader = &mut game.players.get_mut(actor).unwrap().leader;
    let original_leader = leader.replace(c6_sim::model::LeaderKind::Kristina);
    assert!(culture::themed(&game, city, museum.into()));
    assert_eq!(yields(&game), (1400, 1400, 1400));
    game.players.get_mut(actor).unwrap().leader = original_leader;

    // A destroyed record leaves the theming count and still occupies an earlier
    // slot for the repeat-artist check. Replacing it restores natural theming.
    game.systems.culture.destroyed_works.insert(1);
    assert!(!culture::themed(&game, city, museum.into()));
    assert_eq!(yields(&game), (400, 300, 300));
    game.systems.culture.works.push(work(
        city,
        museum.into(),
        0,
        kind,
        "replacement_artist",
        actor,
    ));
    assert!(culture::themed(&game, city, museum.into()));
    assert_eq!(yields(&game), (1400, 1000, 1000));

    let district = game.board.get(plot).unwrap().district.unwrap();
    let intact_culture = c6_sim::query::city_yields(&rules, &game, city).culture;
    let intact_points = culture::city_great_people_points(&rules, &game, city);
    for (district_pillaged, museum_pillaged) in [(false, true), (true, false), (true, true)] {
        let theater = game.districts.get_mut(district).unwrap();
        theater.pillaged = district_pillaged;
        theater.buildings.set_pillaged(museum, museum_pillaged);
        assert!(culture::themed(&game, city, museum.into()));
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
        &[BuildingKind::ArchaeologicalMuseum],
    );
    let district = g.board.get(PlotId(102)).unwrap().district.unwrap();
    let theater = g.districts.get_mut(district).unwrap();
    theater.pillaged = true;
    theater
        .buildings
        .set_pillaged(BuildingKind::ArchaeologicalMuseum, true);
    for i in 0..2 {
        g.systems.culture.works.push(work(
            c,
            BuildingKind::ArchaeologicalMuseum.into(),
            i,
            WorkKind::Artifact,
            "site",
            PlayerId(u32::from(i)),
        ));
    }
    assert!(!culture::work_move_allowed(&g, 0));
    g.systems.culture.works.push(work(
        c,
        BuildingKind::ArchaeologicalMuseum.into(),
        2,
        WorkKind::Artifact,
        "site",
        PlayerId(2),
    ));
    assert!(culture::work_move_allowed(&g, 0));
    assert!(culture::themed(
        &g,
        c,
        BuildingKind::ArchaeologicalMuseum.into()
    ));
    g.systems.culture.works[2].origin = PlayerId(1);
    assert!(!culture::themed(
        &g,
        c,
        BuildingKind::ArchaeologicalMuseum.into()
    ));
}

#[test]
fn park_amenities_refresh_at_activation_and_use_the_four_closest_cities_to_the_south_tip() {
    let mut rules = stock_ruleset();
    rules
        .resources
        .get_mut(ResourceKind::Honey)
        .unwrap()
        .amenity_cities = 1;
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
        .insert(ResourceKind::Honey, 1);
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
    player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    for city in player.cities.clone() {
        if sim.game.cities.get(city).unwrap().production.is_none() {
            c6_sim::production::select(
                &sim.rules,
                &mut sim.game,
                city,
                Production::Unit(UnitKind::Warrior.into()),
            )
            .unwrap();
        }
    }
    sim.execute(actor, c6_sim::Command::EndTurn).unwrap();
}

#[test]
fn culture_view_hides_foreign_works_and_city_removal_preserves_ids() {
    let (r, mut g, c, foreign) = fixture();
    g.systems.culture.works.push(work(
        c,
        BuildingKind::Palace.into(),
        0,
        WorkKind::Writing,
        "ours",
        PlayerId(0),
    ));
    g.systems.culture.works.push(work(
        foreign,
        BuildingKind::Palace.into(),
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
