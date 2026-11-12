//! Migrate historical HP-only synthetic fixtures to physical perimeter inventory.
//! Pillaged walls preserve their old lack of economic/building-strength effects;
//! remaining defense is now derived from installed capacity and absolute injury.
pub fn perimeter(game: &mut c6_sim::model::Game, city: c6_sim::ids::CityId) {
    use c6_sim::model::District;
    let c = game.cities.get(city).unwrap();
    let plot = c.plot;
    let center = c.districts.iter().copied().find(|id| {
        game.districts
            .get(*id)
            .is_some_and(|d| d.kind == "city_center")
    });
    let center = center.unwrap_or_else(|| {
        let id = game.districts.insert(District {
            city,
            plot,
            kind: "city_center".into(),
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(id);
        game.board.get_mut(plot).unwrap().district = Some(id);
        id
    });
    let d = game.districts.get_mut(center).unwrap();
    d.buildings.install("ancient_walls".into());
    d.buildings.set_pillaged("ancient_walls", true);
}
