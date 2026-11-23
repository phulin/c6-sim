use super::RandomPolicy;
use crate::{engine::Command, player_view::PlayerView, systems::SystemCommand};

#[derive(Clone, Copy)]
enum Choice {
    EndTurn,
    Civilization(usize),
}

impl RandomPolicy {
    pub(super) fn choose_end_turn_or_civilization(
        &mut self,
        view: &PlayerView<'_>,
    ) -> Option<Command> {
        let allowed = |command: &Command| self.activation.can_choose_optional(command);
        let end_turn = view.end_turn_option().filter(allowed);
        let civilization = view.civilization_choices();

        // Preserve the legacy family order and weights. Count options from one
        // unit at a time and keep only its unused counts for the final lookup.
        let mut advertised = [false; 2];
        let mut totals = [0; 2];
        let mut unit_counts = Vec::new();
        if let Some(choices) = civilization {
            for unit in choices.optional_unit_ids() {
                let mut unused = [0; 2];
                for (index, commands) in choices
                    .local_options(unit)
                    .into_buckets()
                    .into_iter()
                    .enumerate()
                {
                    advertised[index] |= !commands.is_empty();
                    unused[index] = commands
                        .into_iter()
                        .map(civilization_order)
                        .filter(allowed)
                        .count();
                    totals[index] += unused[index];
                }
                if unused != [0, 0] {
                    unit_counts.push((unit, unused));
                }
            }
        }

        let families: Vec<_> = end_turn
            .as_ref()
            .map(|_| Choice::EndTurn)
            .into_iter()
            .chain(
                advertised
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, present)| present.then_some(Choice::Civilization(index))),
            )
            .collect();
        let start = self.rng.below(u32::try_from(families.len()).ok()?)? as usize;
        for offset in 0..families.len() {
            match families[(start + offset) % families.len()] {
                Choice::EndTurn => return self.rng.below(1).and(end_turn),
                Choice::Civilization(index) => {
                    let Some(mut selected) = u32::try_from(totals[index])
                        .ok()
                        .and_then(|total| self.rng.below(total))
                        .map(|selected| selected as usize)
                    else {
                        continue;
                    };
                    for &(unit, counts) in &unit_counts {
                        if selected < counts[index] {
                            let mut buckets = civilization?.local_options(unit).into_buckets();
                            return std::mem::take(&mut buckets[index])
                                .into_iter()
                                .map(civilization_order)
                                .filter(allowed)
                                .nth(selected);
                        }
                        selected -= counts[index];
                    }
                }
            }
        }
        None
    }
}

fn civilization_order(command: crate::civilization::complete::Command) -> Command {
    Command::System(SystemCommand::Civilization(command))
}
