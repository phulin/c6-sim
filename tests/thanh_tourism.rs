//! Synthetic public-reference tests; no original-game parity claims.
use c6_sim::model::DistrictKind;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use c6_sim::{
    culture::{self, CityBonusKind},
    hex::Board,
    ids::*,
    model::*,
    modifier::{
        Condition, Effect, Modifier, Target,
        recipient::{Adjustment, DistrictCondition},
    },
    production::ConstructionStatus,
    query,
    rules::{DistrictFamily, Ruleset},
    setup::{GameConfig, new_game},
    yields::Yields,
};
fn fixture() -> (Ruleset, Game, CityId, DistrictId) {
    let r = Ruleset::stock();
    let mut g = new_game(
        &r,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.board = Board::new(12, 12, false, Plot::default());
    g.systems.geography = Default::default();
    let city = g.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(65),
        population: 3,
        territory: [PlotId(64), PlotId(65)].into(),
        ..Default::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().cities.push(city);
    let mut thanh = DistrictId::default();
    for (kind, plot) in [
        (DistrictKind::Thanh, PlotId(64)),
        (DistrictKind::CityCenter, PlotId(65)),
    ] {
        let d = g.districts.insert(District {
            city,
            kind: kind.into(),
            fortification: matches!(
                kind,
                DistrictKind::Encampment
                    | DistrictKind::Ikanda
                    | DistrictKind::Thanh
                    | DistrictKind::Oppidum
            )
            .then(Default::default),
            plot,
            ..Default::default()
        });
        g.cities.get_mut(city).unwrap().districts.push(d);
        let tile = g.board.get_mut(plot).unwrap();
        tile.owner = Some(PlayerId(0));
        tile.district = Some(d);
        if kind == DistrictKind::Thanh {
            thanh = d;
        }
    }
    (r, g, city, thanh)
}
fn fly(g: &mut Game, p: PlayerId) {
    g.players
        .get_mut(p)
        .unwrap()
        .technologies
        .insert(TechnologyId::Flight);
}
fn source(r: &Ruleset, g: &Game, p: PlayerId) -> i64 {
    culture::tourism_sources(r, g, p).secular
}
#[test]
fn flight_uses_current_modified_adjacency_excluding_building_and_city_culture() {
    let (mut r, mut g, city, d) = fixture();
    assert_eq!(
        query::district_adjacency(&r, &g, PlotId(64), DistrictKind::Thanh).culture,
        200
    );
    assert_eq!(source(&r, &g, PlayerId(0)), 0);
    fly(&mut g, PlayerId(0));
    assert_eq!(source(&r, &g, PlayerId(0)), 200);
    g.cities
        .get_mut(city)
        .unwrap()
        .district_adjacency_modifiers
        .push(Adjustment {
            conditions: vec![DistrictCondition::Family(DistrictFamily::Encampment)],
            value: 100,
        });
    g.cities.get_mut(city).unwrap().modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::YieldPercent(Yields {
            culture: 100,
            ..Yields::ZERO
        }),
    });
    r.buildings
        .get_mut(c6_sim::model::BuildingKind::Barracks)
        .unwrap()
        .yields
        .culture = 10000;
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install(c6_sim::model::BuildingKind::Barracks);
    assert_eq!(source(&r, &g, PlayerId(0)), 400);
    assert_eq!(
        culture::tourism_sources_in_city(&r, &g, PlayerId(0), city).secular,
        400
    );
    assert_eq!(
        culture::tourism_sources_in_city(&r, &g, PlayerId(0), CityId(999)).secular,
        0
    );
    // Live adjacency, with no stored tourism cache.
    g.board.get_mut(PlotId(65)).unwrap().district = None;
    assert_eq!(source(&r, &g, PlayerId(0)), 0);
}
#[test]
fn pillage_incomplete_and_current_owner_flight_are_observed() {
    let (r, mut g, city, d) = fixture();
    fly(&mut g, PlayerId(0));
    g.districts.get_mut(d).unwrap().pillaged = true;
    assert_eq!(source(&r, &g, PlayerId(0)), 0);
    g.districts.get_mut(d).unwrap().pillaged = false;
    g.districts.get_mut(d).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(source(&r, &g, PlayerId(0)), 0);
    g.districts.get_mut(d).unwrap().construction = ConstructionStatus::Complete;
    g.cities.get_mut(city).unwrap().owner = PlayerId(1);
    g.players.get_mut(PlayerId(0)).unwrap().cities.clear();
    g.players.get_mut(PlayerId(1)).unwrap().cities.push(city);
    for plot in [PlotId(64), PlotId(65)] {
        g.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    }
    assert_eq!(source(&r, &g, PlayerId(0)), 0);
    assert_eq!(source(&r, &g, PlayerId(1)), 0);
    fly(&mut g, PlayerId(1));
    assert_eq!(source(&r, &g, PlayerId(1)), 200);
}
#[test]
fn modifiers_kenzo_and_live_per_rival_settlement_do_not_double_convert() {
    let (r, mut g, city, _) = fixture();
    fly(&mut g, PlayerId(0));
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert(TechnologyId::Computers);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .insert(CivicId::Environmentalism);
    assert_eq!(source(&r, &g, PlayerId(0)), 300);
    assert_eq!(culture::tourism_with_rules(&r, &g, PlayerId(0)), 300);
    g.systems
        .culture
        .people_effects
        .cities
        .entry(city)
        .or_default()
        .insert(CityBonusKind::AdjacencyTourism, 1);
    assert_eq!(culture::tourism_with_rules(&r, &g, PlayerId(0)), 600);
    g.systems.culture.people_effects.cities.clear();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .met
        .insert(PlayerId(1));
    assert_eq!(
        culture::tourism_to_with_rules(&r, &g, PlayerId(0), PlayerId(1)),
        300
    );
    g.systems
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
            until: g.turn + 1,
        });
    let expected = culture::tourism_to_with_rules(&r, &g, PlayerId(0), PlayerId(1));
    assert_eq!(expected, 375);
    culture::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(
        g.systems.culture.tourism_by_target[&PlayerId(0)][&PlayerId(1)],
        expected
    );
    let serialized = serde_json::to_string(&g).unwrap();
    let restored: Game = serde_json::from_str(&serialized).unwrap();
    assert_eq!(source(&r, &restored, PlayerId(0)), 300);
}
