//! Actor-owned primitive choices. Navigation and compound domains have their own
//! observation-only families; this adapter never queries target movement legality.
use super::*;
use crate::visibility::Observation;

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
    for government in rules.governments.keys() {
        choices.push(Command::SetGovernment {
            government: government.clone(),
        });
    }
    for (id, unit) in &view.units {
        if unit.owned.is_none() {
            continue;
        }
        choices.extend([
            Command::SkipUnit { unit: *id },
            Command::FortifyUnit { unit: *id },
            Command::PromoteUnit { unit: *id },
            Command::UpgradeUnit { unit: *id },
        ]);
        // This local footprint check is conservative but not a complete
        // knowledge boundary: resource-sensitive builder eligibility still needs
        // extraction from truth validation, just like spatial construction.
        if game
            .board
            .neighbors(unit.plot)
            .iter()
            .all(|p| view.visible.contains(p))
        {
            choices.extend([
                Command::RepairTile { builder: *id },
                Command::RemoveFeature { builder: *id },
            ]);
            for improvement in rules.improvements.keys() {
                choices.push(Command::ImproveTile {
                    builder: *id,
                    improvement: improvement.clone(),
                });
            }
        }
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
    choices
        .into_iter()
        .filter(|c| actions::validate(rules, game, actor, c).is_ok())
        .collect()
}
