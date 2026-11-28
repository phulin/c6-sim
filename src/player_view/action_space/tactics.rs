use super::{ActionSpace, PlayerView};
use crate::{
    fortifications::FortifiedSiteId,
    tactics::{Command, borrowed::family, local_actions::TacticalAvailability},
};

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    let Some(orders) = view.tactical_orders() else {
        return;
    };
    let scopes = orders.scopes();
    let has_captures = view.has_civilian_capture_contacts();
    let mut units: Vec<_> = view.owned_units().collect();
    units.sort_unstable_by_key(|&(id, _)| id);

    let mut known = Vec::new();
    let mut paradrops = Vec::new();
    let mut conditional = Vec::new();
    for (id, unit) in units {
        let options = if scopes.binary_search(&id).is_ok() {
            orders.options(id)
        } else {
            Default::default()
        };
        let mut unit_known = options.known.into_iter();
        known.extend(unit_known.by_ref().take(options.escort_count));
        if view.may_offer_promotion_options(id, unit) {
            known.extend(
                view.promotion_options(id)
                    .map(|promotion| Command::Promote {
                        unit: id,
                        promotion: promotion.into(),
                    }),
            );
        }
        known.extend(unit_known);
        paradrops.extend(options.paradrop);
        conditional.extend(options.before_capture);
        if has_captures && view.may_offer_civilian_captures(id, unit) {
            conditional.extend(view.civilian_capture_options(id).into_iter().map(|target| {
                Command::CaptureCivilian {
                    unit: id,
                    target: target.target,
                }
            }));
        }
        conditional.extend(options.after_capture);
    }
    for (id, _) in view.owned_unplaced_units() {
        known.extend(
            view.promotion_options(id)
                .map(|promotion| Command::Promote {
                    unit: id,
                    promotion: promotion.into(),
                }),
        );
    }

    add_defensive_strikes(view, out, &mut conditional);
    // Paradrops precede the per-unit and defensive conditional orders.
    paradrops.append(&mut conditional);
    if !known.is_empty() {
        out.families.push(family(known, None));
    }
    if !paradrops.is_empty() {
        out.families
            .push(family(paradrops, Some(TacticalAvailability::Conditional)));
    }
}

fn add_defensive_strikes(
    view: &PlayerView<'_>,
    out: &mut ActionSpace,
    conditional: &mut Vec<Command>,
) {
    if !view.has_defensive_strike_contacts() {
        return;
    }
    let mut sites: Vec<_> = view.defensive_strike_sites().collect();
    sites.sort_unstable_by_key(|&site| (matches!(site, FortifiedSiteId::City(_)), site));
    for site in sites {
        let mut unconfirmed = Vec::new();
        for entry in view.defensive_strike_options(site) {
            let target = entry.target;
            let command = match site {
                FortifiedSiteId::City(city) => Command::CityRangedAttack { city, target },
                FortifiedSiteId::District(district) => {
                    Command::DistrictRangedAttack { district, target }
                }
            };
            match entry.availability {
                TacticalAvailability::Conditional => conditional.push(command),
                TacticalAvailability::Unconfirmed => match site {
                    FortifiedSiteId::City(_) => unconfirmed.push(command),
                    FortifiedSiteId::District(_) => out.families.push(family(
                        vec![command],
                        Some(TacticalAvailability::Unconfirmed),
                    )),
                },
            }
        }
        if !unconfirmed.is_empty() {
            out.families
                .push(family(unconfirmed, Some(TacticalAvailability::Unconfirmed)));
        }
    }
}
