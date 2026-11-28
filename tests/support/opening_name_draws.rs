use c6_sim::model::Game;

pub fn name_draw_count(game: &Game) -> usize {
    game.systems.geography.river_names.len()
        + game
            .systems
            .geography
            .terrain_territories
            .deserts
            .values()
            .filter(|territory| territory.name.is_some())
            .count()
        + game
            .systems
            .geography
            .water_territories
            .territories
            .values()
            .filter(|territory| territory.name.is_some())
            .count()
        + game
            .systems
            .environment
            .volcano_sites
            .iter()
            .flatten()
            .filter(|site| site.name_ordinal.is_some())
            .count()
}
