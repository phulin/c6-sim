use super::{ActionFamily, ActionSpace, Availability, PlayerView};
use crate::{
    engine::{Command, Currency, Obligation},
    ids::CityId,
    model::Production,
    production::{QueueEdit, check_append},
    query::construction::player::ConstructionMethod,
};

pub(super) fn add(view: &PlayerView<'_>, cities: &[CityId], out: &mut ActionSpace) {
    if cities.is_empty() {
        return;
    }

    let construction = view.construction();
    for &city in cities {
        let Some(data) = view.owned_city(city) else {
            continue;
        };
        let Ok(local) = construction.city(city) else {
            continue;
        };
        let queue = &data.production_bank.queue;
        let starting = data.production.is_none() && queue.is_empty();
        let queue_order = |edit| Command::EditProductionQueue { city, edit };
        let mut edits = Vec::new();
        if data.production.is_some() {
            edits.push(queue_order(QueueEdit::RemoveActive));
        }
        for index in 0..queue.len() as u8 {
            edits.push(queue_order(QueueEdit::Remove { index }));
            let swap = QueueEdit::SwapActive { index };
            if construction.assess_queue_edit(city, &swap).is_ok() {
                edits.push(queue_order(swap));
            }
            edits.extend(
                (0..queue.len() as u8)
                    .filter(|&to| to != index)
                    .map(|to| queue_order(QueueEdit::Move { from: index, to })),
            );
        }
        if data.production.is_none()
            && !queue.is_empty()
            && construction
                .assess_queue_edit(city, &QueueEdit::Retry)
                .is_ok()
        {
            edits.push(queue_order(QueueEdit::Retry));
        }

        let resolves_production = out.obligations.contains(&Obligation::Production(city));
        local.visit_candidates(|item, assess| {
            let spatial = matches!(
                item,
                Production::District { .. } | Production::Wonder { .. }
            );
            // Shared availability keeps a directly selectable order and its
            // initial Append in the same family when they start production.
            let append = || queue_order(QueueEdit::Append { item: item.clone() });
            if !starting
                && !spatial
                && let Some(choice) = assess(ConstructionMethod::Append)
            {
                if choice.availability == Availability::Known {
                    edits.push(append());
                } else {
                    out.push(
                        ActionFamily::Base(vec![append()]),
                        choice.availability,
                        Vec::new(),
                    );
                }
            }
            if let Some(choice) = assess(ConstructionMethod::Select) {
                let mut commands = vec![Command::SetProduction {
                    city,
                    production: item.clone(),
                }];
                if (starting || spatial) && check_append(view.rules, data, item).is_ok() {
                    if !starting && choice.availability == Availability::Known {
                        edits.push(append());
                    } else {
                        commands.push(append());
                    }
                }
                out.push(
                    ActionFamily::Base(commands),
                    choice.availability,
                    resolves_production
                        .then_some(Obligation::Production(city))
                        .into_iter()
                        .collect(),
                );
            }
            if matches!(
                item,
                Production::Unit(_) | Production::Building(_) | Production::District { .. }
            ) {
                for currency in [Currency::Gold, Currency::Faith] {
                    if let Some(choice) = assess(ConstructionMethod::Purchase(currency)) {
                        out.push(
                            ActionFamily::Base(vec![Command::Purchase {
                                city,
                                item: item.clone(),
                                currency,
                            }]),
                            choice.availability,
                            Vec::new(),
                        );
                    }
                }
            }
        });
        if !edits.is_empty() {
            out.push(ActionFamily::Base(edits), Availability::Known, Vec::new());
        }
    }
}
