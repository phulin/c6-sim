//! Actor-owned primitive choices. Navigation and compound domains have their own
//! observation-only families; this adapter never queries target movement legality.
use super::*;
use crate::{
    research::{ResearchKind, policy::Choices as ResearchChoices},
    visibility::Observation,
};

pub(crate) fn observed_primitive_choices(
    rules: &Ruleset,
    game: &Game,
    view: &Observation,
) -> Vec<Command> {
    if game.phase == Phase::Finished {
        return Vec::new();
    }
    let actor = view.player_id;
    let research = ResearchChoices::new(rules, game, actor, &view.pending_obligations, None);
    let mut choices = Vec::new();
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
        if let Some(owned) = &unit.owned {
            choices.extend(crate::unit_orders::policy::choices(*id, owned));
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
    actions::retain_observed_primitives(rules, game, view, &mut choices);
    let mut ordered: Vec<_> = ResearchKind::ALL
        .into_iter()
        .flat_map(|kind| research.direct(kind))
        .collect();
    ordered.append(&mut choices);
    // The projected trees already resolved reachability.
    if let Some(trees) = &view.domains.research_trees {
        let research = research.with_projection(trees);
        for kind in ResearchKind::ALL {
            ordered.extend(research.destinations(kind));
            ordered.extend(research.cancel(kind));
        }
    }
    ordered.extend(super::workers::observed_choices(rules, view));
    ordered
}
