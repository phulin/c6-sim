use c6_sim::{
    Command, Simulator,
    ids::{CityId, PlayerId},
    model::PlayerKind,
};

/// Stage a founded capital for fixtures that start after City-State founding.
pub fn found_city_state_capital(sim: &mut Simulator, city_state: PlayerId) -> CityId {
    assert_eq!(
        sim.game.players.get(city_state).unwrap().kind,
        PlayerKind::CityState
    );
    let previous_actor = sim.game.active_player;
    sim.game.active_player = city_state;
    let option = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .expect("City-State has a starting Settler");
    sim.execute(
        city_state,
        Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        },
    )
    .unwrap();
    sim.game.active_player = previous_actor;
    sim.game.players.get(city_state).unwrap().capital.unwrap()
}
