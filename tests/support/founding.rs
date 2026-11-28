use c6_sim::{Command, Simulator, ids::PlayerId};

/// Found a city through the active player's advertised starting choice.
#[track_caller]
pub fn found_first_city(sim: &mut Simulator, actor: PlayerId) {
    let option = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .expect("fixture requires an advertised founding option");
    sim.execute(
        actor,
        Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        },
    )
    .unwrap();
}
