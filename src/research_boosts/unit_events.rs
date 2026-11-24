use super::{Condition, Metric, catalog, evaluate, stock_boost_player};
use crate::{
    civilization::{ContentKind, is_kind},
    content::STOCK_RULESET_ID,
    ids::PlayerId,
    model::Game,
    research::{self, ResearchKind},
    rules::Ruleset,
};

pub(crate) fn unit_registered(rules: &Ruleset, game: &mut Game, owner: PlayerId, kind: &str) {
    apply(
        rules,
        game,
        owner,
        catalog::UNIT_CREATION,
        |condition| match condition {
            Condition::AtLeast(Metric::Units(required), _) => {
                is_kind(rules, ContentKind::Unit, kind, required)
            }
            Condition::AtLeast(Metric::GreatPeopleClass(_), _) => false,
            _ => true,
        },
    );
}

pub(crate) fn formation_changed(rules: &Ruleset, game: &mut Game, owner: PlayerId, size: u8) {
    let trigger = match size {
        2 => (ResearchKind::Civic, "mobilization"),
        3 => (ResearchKind::Technology, "combined_arms"),
        _ => return,
    };
    apply(rules, game, owner, &[trigger], |_| true);
}

fn apply(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    triggers: &[(ResearchKind, &'static str)],
    matches_event: impl Fn(&Condition) -> bool,
) {
    if rules.id != STOCK_RULESET_ID {
        return;
    }
    let Some(player) = stock_boost_player(game, owner) else {
        return;
    };
    let evaluation = evaluate::Evaluation::new(
        rules,
        game,
        owner,
        player,
        evaluate::PlotSources::Board,
        None,
    );
    let eligible: Vec<_> = triggers
        .iter()
        .filter_map(|&(kind, key)| catalog::automatic_entry(rules, kind, key))
        .filter(|entry| {
            entry.kind.can_receive_boost(player, entry.key)
                && matches_event(entry.condition)
                && evaluate::matches(&evaluation, entry.condition)
        })
        .collect();
    for entry in eligible {
        if research::grant_boost(rules, game, owner, entry.key, entry.kind)
            .expect("unit event trigger references known research")
        {
            game.flow.pending_research_boosts.push(entry.key.to_owned());
        }
    }
}
