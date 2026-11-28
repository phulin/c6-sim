use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::membership::TechnologyId;
use c6_sim::{
    civilization::{Ability, traits::Trait},
    content::stock_ruleset,
    ids::*,
    model::*,
    religion::{self, BeliefId},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};

const INDIA: PlayerId = PlayerId(0);
const OTHER: PlayerId = PlayerId(1);
const TRAIT_OWNER: CivilizationKind = CivilizationKind::Canada;

fn district(
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
    buildings: &[BuildingKind],
) {
    let id = game.districts.insert(District {
        city,
        plot,
        kind,
        buildings: buildings.iter().copied().collect(),
        ..Default::default()
    });
    let city = game.cities.get_mut(city).unwrap();
    city.districts.push(id);
    city.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.district = Some(id);
    tile.owner = Some(city.owner);
}

fn fixture() -> (Ruleset, Game, CityId, CityId) {
    let mut rules = stock_ruleset();
    // A different civilization key exercises dispatch through installed traits.
    rules.civilizations.insert(
        TRAIT_OWNER,
        rules.civilizations[CivilizationKind::India].clone(),
    );
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.faith = 100_000.into();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        player.leader = Some(LeaderKind::Trajan);
    }
    let indian = game.players.get_mut(INDIA).unwrap();
    indian.civilization = Some(PlayerCivilization::Major(TRAIT_OWNER));
    indian.leader = Some(LeaderKind::Gandhi);
    indian.technologies.insert(TechnologyId::Writing);
    for plot in &mut game.board.plots {
        *plot = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    game.board.cliff_edges.clear();
    let [home, peer] = [(INDIA, PlotId(10)), (OTHER, PlotId(25))].map(|(owner, plot)| {
        let city = game.cities.insert(City {
            plot,
            owner,
            founder: owner,
            population: 6,
            hp: 200,
            ..Default::default()
        });
        game.board.get_mut(plot).unwrap().city = Some(city);
        let player = game.players.get_mut(owner).unwrap();
        player.cities.push(city);
        player.capital = Some(city);
        district(
            &mut game,
            city,
            plot,
            DistrictKind::CityCenter,
            &[BuildingKind::Palace],
        );
        city
    });
    let neighbors = game.board.neighbors(PlotId(10));
    district(
        &mut game,
        home,
        neighbors[0],
        DistrictKind::HolySite,
        &[BuildingKind::Shrine, BuildingKind::Temple],
    );
    district(&mut game, home, neighbors[1], DistrictKind::Campus, &[]);
    visibility::refresh_visibility(&rules, &mut game);
    (rules, game, home, peer)
}

fn faith(game: &mut Game, founder: PlayerId, name: &str, beliefs: &[BeliefId]) -> ReligionId {
    game.world.religions.insert(Religion {
        founder,
        name: name.into(),
        beliefs: beliefs.iter().copied().collect(),
        holy_city: None,
    })
}

#[test]
fn route_owner_dharma_doubles_both_contributions_in_the_shared_pressure_pipeline() {
    let (rules, mut game, origin, destination) = fixture();
    let home = faith(&mut game, INDIA, "Origin faith", &[]);
    let abroad = faith(&mut game, OTHER, "Destination faith", &[]);
    game.players.get_mut(INDIA).unwrap().religion = Some(home);
    game.players.get_mut(OTHER).unwrap().religion = Some(abroad);
    for (city, religion) in [(origin, home), (destination, abroad)] {
        let c = game.cities.get_mut(city).unwrap();
        c.religious_pressure.insert(religion, 4000);
        religion::recompute_followers(c);
    }
    let mut no_route = game.clone();
    let trader = game.units.insert(Unit {
        owner: INDIA,
        kind: UnitKind::Trader,
        plot: game.cities.get(origin).unwrap().plot,
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(INDIA).unwrap().units.push(trader);
    game.trade_routes.insert(TradeRoute {
        owner: INDIA,
        origin,
        destination,
        trader,
        path: vec![
            game.cities.get(origin).unwrap().plot,
            game.cities.get(destination).unwrap().plot,
        ],
        path_domains: Vec::new(),
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    });
    let mut ordinary = game.clone();
    let mut ordinary_rules = rules.clone();
    ordinary_rules
        .civilizations
        .get_mut(TRAIT_OWNER)
        .unwrap()
        .abilities
        .retain(|ability| !matches!(ability, Ability::Rule(Trait::Dharma)));
    let pressure = |g: &Game, city: CityId, r: ReligionId| {
        g.cities
            .get(city)
            .unwrap()
            .religious_pressure
            .get(&r)
            .copied()
            .unwrap_or(0)
    };
    for round in 1..=2 {
        for actor in [INDIA, OTHER] {
            religion::on_player_turn(&rules, &mut no_route, actor);
            religion::on_player_turn(&ordinary_rules, &mut ordinary, actor);
            religion::on_player_turn(&rules, &mut game, actor);
        }
        let outgoing = pressure(&no_route, destination, home);
        let returning = pressure(&no_route, origin, abroad);
        assert_eq!(pressure(&game, destination, home) - outgoing, 2 * round);
        assert_eq!(pressure(&ordinary, destination, home) - outgoing, round);
        assert_eq!(pressure(&game, origin, abroad) - returning, round);
        assert_eq!(pressure(&ordinary, origin, abroad) - returning, round / 2);
    }
    assert_eq!(game.rng, no_route.rng);
}
