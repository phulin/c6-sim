//! cargo run --release --example self_play
use c6_sim::{
    content::stock_ruleset,
    engine::Simulator,
    policy::run_self_play,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rules = Arc::new(stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            seed: 42,
            turn_limit: 50,
            ..GameConfig::default()
        },
    )?;
    let mut sim = Simulator::new(rules, game)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&run_self_play(&mut sim)?)?
    );
    Ok(())
}
