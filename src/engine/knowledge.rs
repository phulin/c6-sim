//! Actor-owned primitive choices. Navigation and compound domains have their own
//! observation-only families; this adapter never queries target movement legality.
use super::*;
use crate::{research::SelectionPlan, visibility::Observation};

pub(crate) fn observed_primitive_choices(
    rules: &Ruleset,
    game: &Game,
    view: &Observation,
) -> Vec<Command> {
    if game.phase == Phase::Finished {
        return Vec::new();
    }
    let actor = view.player_id;
    let mut choices = Vec::new();
    for technology in rules.technologies.keys() {
        choices.push(Command::ChooseResearch {
            technology: technology.clone(),
        });
    }
    for civic in rules.civics.keys() {
        choices.push(Command::ChooseCivic {
            civic: civic.clone(),
        });
    }
    for government in rules
        .governments
        .keys()
        .filter(|_| !view.player.in_anarchy())
    {
        choices.push(Command::SetGovernment {
            government: government.clone(),
        });
    }
    for (id, unit) in &view.units {
        let Some(own) = &unit.owned else { continue };
        choices.push(Command::SkipUnit { unit: *id });
        if !own.movement.is_empty() {
            choices.extend([
                Command::FortifyUnit { unit: *id },
                Command::FortifyUntilHealed { unit: *id },
                Command::RestAndRepair { unit: *id },
                Command::SleepUnit { unit: *id },
                Command::AlertUnit { unit: *id },
            ]);
        }
        if !own.needs_orders() {
            choices.push(Command::WakeUnit { unit: *id });
        }
        if own.hp == 100 {
            choices.push(Command::DisbandUnit { unit: *id });
        }
        choices.push(Command::AutomateExploration { unit: *id });
    }
    for (id, city) in &view.cities {
        let Some(own) = &city.owned else { continue };
        for focus in [
            CitizenFocus::Balanced,
            CitizenFocus::Food,
            CitizenFocus::Production,
            CitizenFocus::Gold,
            CitizenFocus::Science,
            CitizenFocus::Culture,
            CitizenFocus::Faith,
        ] {
            choices.push(Command::SetCitizenFocus { city: *id, focus });
        }
        for plot in &own.territory {
            for worked in [false, true] {
                choices.push(Command::AssignCitizen {
                    city: *id,
                    plot: *plot,
                    worked,
                });
            }
        }
    }
    for obligation in &view.pending_obligations {
        if let Obligation::CapturedCity(city) = obligation {
            for disposition in [
                crate::systems::CaptureDisposition::Keep,
                crate::systems::CaptureDisposition::Raze,
                crate::systems::CaptureDisposition::Liberate,
            ] {
                choices.push(Command::System(
                    crate::systems::SystemCommand::ResolveCapturedCity {
                        city: *city,
                        disposition,
                    },
                ));
            }
        }
    }
    choices.push(Command::EndTurn);
    // Validation here is confined to the own-state primitive predicates above.
    // No Move, Attack, diplomacy, ballot, policy-product or spatial-production
    // target is ever passed through a truth legality oracle for advertisement.
    actions::retain_observed_primitives(
        rules,
        game,
        actor,
        &view.pending_obligations,
        &mut choices,
    );
    // The projected trees have already resolved prerequisite eligibility.
    if let Some(trees) = &view.domains.research_trees
        && !view
            .pending_obligations
            .iter()
            .any(|need| need.priority().blocking_message().is_some())
    {
        for kind in crate::research::ResearchKind::ALL {
            let track = kind.track(&view.player);
            for destination in trees.track(kind).nodes.keys() {
                if track.is_new_destination(destination) {
                    choices.push(Command::ChooseResearchDestination {
                        kind,
                        destination: destination.clone(),
                    });
                }
            }
            if SelectionPlan::cancel_destination(&view.player, kind).is_some() {
                choices.push(Command::CancelResearchDestination { kind });
            }
        }
    }
    choices.extend(super::workers::observed_choices(rules, view));
    choices
}
