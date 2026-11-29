use super::{DistrictBonusKind::*, regional_bonuses};
use crate::{
    hex::Board,
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{BuildingKind, City, District, DistrictKind, Game, Plot},
    production::ConstructionStatus,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::collections::BTreeMap;

fn game_and_recipient() -> (Game, CityId, CityId) {
    let mut game = new_game(
        &Ruleset::stock(),
        GameConfig {
            major_players: 1,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.board = Board::new(24, 1, false, Plot::default());
    let recipient = game.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(0),
        ..City::default()
    });
    let source = game.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(5),
        ..City::default()
    });
    (game, recipient, source)
}

fn district(
    game: &mut Game,
    city: CityId,
    plot: u32,
    kind: DistrictKind,
    building: BuildingKind,
) -> DistrictId {
    let mut site = District {
        city,
        kind,
        plot: PlotId(plot),
        ..District::default()
    };
    site.buildings.install(building);
    game.districts.insert(site)
}

#[test]
fn regional_grants_follow_live_range_buildings_and_ownership() {
    let (mut game, recipient, source) = game_and_recipient();
    let factory = district(
        &mut game,
        source,
        9,
        DistrictKind::IndustrialZone,
        BuildingKind::Factory,
    );
    let power_plant = district(
        &mut game,
        source,
        6,
        DistrictKind::IndustrialZone,
        BuildingKind::OilPowerPlant,
    );
    let zoo = district(
        &mut game,
        source,
        6,
        DistrictKind::EntertainmentComplex,
        BuildingKind::Zoo,
    );
    assert_eq!(regional_bonuses(&game, recipient), (0, 0));

    game.systems.culture.people_effects.districts.extend([
        (
            factory,
            BTreeMap::from([(RegionalRange, 3), (RegionalProduction, 200)]),
        ),
        (power_plant, BTreeMap::from([(RegionalProduction, 100)])),
        (zoo, BTreeMap::from([(RegionalAmenities, 2)])),
    ]);
    assert_eq!(regional_bonuses(&game, recipient), (200, 2));

    let factory_buildings = &mut game.districts.get_mut(factory).unwrap().buildings;
    factory_buildings.set_pillaged(BuildingKind::Factory, true);
    assert_eq!(regional_bonuses(&game, recipient), (100, 2));
    game.districts
        .get_mut(factory)
        .unwrap()
        .buildings
        .remove(BuildingKind::Factory);
    assert_eq!(regional_bonuses(&game, recipient), (100, 2));
    game.districts.get_mut(zoo).unwrap().pillaged = true;
    assert_eq!(regional_bonuses(&game, recipient), (100, 0));
    let live = game.districts.get_mut(factory).unwrap();
    live.buildings.install(BuildingKind::Factory);
    live.plot = PlotId(10);
    assert_eq!(regional_bonuses(&game, recipient), (100, 0));
    game.districts.get_mut(power_plant).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(regional_bonuses(&game, recipient), (0, 0));

    game.systems
        .culture
        .people_effects
        .districts
        .get_mut(&factory)
        .unwrap()
        .insert(RegionalRange, -7);
    assert_eq!(regional_bonuses(&game, recipient), (200, 0));
    game.cities.get_mut(source).unwrap().owner = PlayerId(1);
    assert_eq!(regional_bonuses(&game, recipient), (0, 0));
    game.cities.get_mut(recipient).unwrap().owner = PlayerId(1);
    assert_eq!(regional_bonuses(&game, recipient), (200, 0));
    game.districts.remove(factory);
    assert_eq!(regional_bonuses(&game, recipient), (0, 0));
}
