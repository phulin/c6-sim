//! Migrate historical HP-only synthetic fixtures to physical perimeter inventory.
//! Pillaged Walls supply Outer Defenses capacity. They also add strength while some Outer Defenses HP remains.
use c6_sim::model::DistrictKind;
pub fn perimeter(game: &mut c6_sim::model::Game, city: c6_sim::ids::CityId) {
    use c6_sim::model::District;
    let c = game.cities.get(city).unwrap();
    let plot = c.plot;
    let center = c.districts.iter().copied().find(|id| {
        game.districts
            .get(*id)
            .is_some_and(|d| d.kind == DistrictKind::CityCenter)
    });
    let center = center.unwrap_or_else(|| {
        let id = game.districts.insert(District {
            city,
            plot,
            kind: DistrictKind::CityCenter,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(id);
        game.board.get_mut(plot).unwrap().district = Some(id);
        id
    });
    let d = game.districts.get_mut(center).unwrap();
    d.buildings
        .install(c6_sim::model::BuildingKind::AncientWalls);
    d.buildings
        .set_pillaged(c6_sim::model::BuildingKind::AncientWalls, true);
}
