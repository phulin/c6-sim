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

pub fn assert_opening_gameplay_matches(a: &Game, b: &Game) {
    // Initial unit sight can consume gameplay draws for generated features.
    let a_names = name_draw_count(a);
    let b_names = name_draw_count(b);
    let (earlier, later) = if a_names <= b_names { (a, b) } else { (b, a) };
    let mut advanced = earlier.rng.gameplay.clone();
    for _ in 0..a_names.abs_diff(b_names) {
        advanced.next_u64();
    }
    assert_eq!(
        advanced, later.rng.gameplay,
        "opening name draws {a_names} and {b_names}"
    );
}
