use super::*;
use crate::{
    policy::{DecisionIndexes, DecisionInputMode},
    rules::Ruleset,
};

/// Construct external choices from the supplied view. No Game, reconstructed
/// board, hidden target lookup, validation oracle, or random draws are used.
pub fn from_observation(rules: &Ruleset, o: &crate::visibility::Observation) -> ActionSpace {
    from_observation_with_indexes(rules, o, None, DecisionInputMode::Full)
}

pub(crate) fn from_observation_with_indexes(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
    indexes: Option<&DecisionIndexes<'_, '_>>,
    mode: DecisionInputMode,
) -> ActionSpace {
    let include_borrowed = mode != DecisionInputMode::StockOptional;
    let mut out = ActionSpace {
        obligations: o.pending_obligations.clone(),
        ..ActionSpace::default()
    };
    if !o.player.alive {
        return out;
    }
    match &o.action_choices {
        Some(commands) => out.extend_finite(
            commands
                .iter()
                .filter(|command| {
                    o.construction.is_none()
                        || !matches!(
                            command,
                            crate::engine::Command::SetProduction { .. }
                                | crate::engine::Command::Purchase { .. }
                        )
                })
                .cloned(),
            &o.pending_obligations,
        ),
        None => missing(
            &mut out,
            ActionDomain::Primitive,
            "Rules-dependent owned primitive choices were not requested",
        ),
    }
    if let Some(view) = &o.domains.ordinary_content {
        if o.player.kind == crate::model::PlayerKind::Major
            && !o.player.in_anarchy()
            && let Some(quote) = &view.policy_quote
        {
            let options = PolicyLoadoutOptions {
                slots: view.slots,
                maximum_cards: view.maximum_cards,
                quote: quote.clone(),
                current: view.current.clone(),
                cards: view
                    .cards
                    .iter()
                    .filter(|c| c.unavailable_reason.is_none())
                    .map(|c| PolicyOption {
                        key: c.key.clone(),
                        slot: c.slot,
                    })
                    .collect(),
            };
            if options.first_change().is_some() {
                out.push(
                    ActionFamily::PolicyLoadout(options),
                    Availability::Known,
                    o.pending_obligations
                        .iter()
                        .filter(|need| **need == crate::engine::Obligation::PolicyLoadout)
                        .cloned()
                        .collect(),
                );
            }
        }
    } else if o.player.kind == crate::model::PlayerKind::Major {
        missing(
            &mut out,
            ActionDomain::Government,
            "Owned policy eligibility and slot context were not requested",
        );
    }
    let harvest = include_borrowed
        .then(|| crate::engine::observed_harvest_choices(rules, o))
        .into_iter()
        .flatten();
    out.extend_finite(
        crate::unit_economy::observed_upgrades(rules, o)
            .into_iter()
            .chain(harvest),
        &o.pending_obligations,
    );
    if include_borrowed {
        super::domains::add_navigation(&mut out, rules, o);
    }
    super::domains::add_environment(&mut out, rules, o);
    if include_borrowed {
        super::economy::add_city_economy(&mut out, rules, o);
    }
    if o.domains.tactics.is_some() {
        out.families
            .extend(crate::tactics::action_options_with_ordinary_attacks(
                rules,
                o,
                include_borrowed,
            ));
    } else {
        missing(
            &mut out,
            ActionDomain::Tactics,
            "Tactical decision context was not requested",
        );
    }
    if o.domains.civilization.is_some() {
        out.families
            .extend(crate::civilization::complete::action_options(rules, o));
    } else {
        missing(
            &mut out,
            ActionDomain::Civilization,
            "Owned civilization action context was not requested",
        );
    }
    if o.domains.congress.is_some() {
        out.families
            .extend(crate::congress::action_options(rules, o));
    } else {
        missing(
            &mut out,
            ActionDomain::Congress,
            "Public Congress decision context was not requested",
        );
    }
    if o.domains
        .culture
        .as_ref()
        .is_some_and(|v| v.actions.is_some())
        && o.domains.people.is_some()
    {
        out.families
            .extend(crate::culture::action_options(rules, o));
    } else {
        missing(
            &mut out,
            ActionDomain::Culture,
            "Owned culture action context was not requested",
        );
    }
    if o.domains.rock_bands.is_none() {
        missing(
            &mut out,
            ActionDomain::RockBand,
            "Owned Rock Band state was not requested",
        );
    }
    out.families.extend(crate::air::action_options(rules, o));
    // Domain owners are replacing the old truth-filtered compatibility lists.
    // A missing adapter remains explicit during that integration.
    if o.domains.religion.is_some() {
        out.families
            .extend(crate::religion::action_options(rules, o));
    } else {
        missing(
            &mut out,
            ActionDomain::Religion,
            "Owned religion action context was not requested",
        );
    }
    if o.domains.diplomacy.is_some() {
        out.families
            .extend(crate::diplomacy::action_options(rules, o));
    } else {
        missing(
            &mut out,
            ActionDomain::Diplomacy,
            "Owned diplomacy action context was not requested",
        );
    }
    out.families
        .extend(crate::espionage::action_options(rules, o));
    super::trade::add_trade(&mut out, rules, o);
    if include_borrowed {
        add_construction(&mut out, rules, o, indexes);
    }
    out
}

fn add_construction(
    out: &mut ActionSpace,
    rules: &Ruleset,
    o: &crate::visibility::Observation,
    indexes: Option<&DecisionIndexes<'_, '_>>,
) {
    if let Some(facts) = &o.construction {
        if !facts
            .district_pricing
            .as_ref()
            .is_some_and(|context| context.valid_for(rules, &o.player, o.player_id))
            && o.cities.iter().any(|(_, c)| {
                c.owned
                    .as_ref()
                    .is_some_and(|city| city.owner == o.player_id)
            })
        {
            missing(
                out,
                ActionDomain::Primitive,
                "Owned district pricing context is missing or invalid",
            );
        }
        if facts.trader_capacity_available.is_none()
            && rules.units.values().any(|def| def.can_trade)
            && o.cities.iter().any(|(_, c)| {
                c.owned
                    .as_ref()
                    .is_some_and(|city| city.owner == o.player_id)
            })
        {
            missing(
                out,
                ActionDomain::Primitive,
                "Owned Trader acquisition capacity context is missing",
            );
        }
        out.families.extend(
            crate::query::construction::observed_production_options_with_catalog(
                rules,
                o,
                indexes.map(|indexes| &indexes.construction),
            ),
        );
        if o.cities
            .iter()
            .any(|(id, c)| c.owned.is_some() && !facts.cities.contains_key(id))
        {
            missing(
                out,
                ActionDomain::Primitive,
                "An owned city construction context is missing",
            );
        }
    } else {
        missing(
            out,
            ActionDomain::Primitive,
            "Owned construction context was not requested",
        );
    }
}
pub(super) fn missing(out: &mut ActionSpace, domain: ActionDomain, reason: &str) {
    if !out.unavailable_domains.iter().any(|m| m.domain == domain) {
        out.unavailable_domains.push(UnavailableDomain {
            domain,
            reason: reason.into(),
        });
    }
}
/// Neighbor IDs from public board dimensions; this never reads plot contents.
pub fn neighbors(o: &crate::visibility::Observation, plot: PlotId) -> Vec<PlotId> {
    crate::hex::HexGeometry::new(o.width, o.height, o.wrap_x)
        .map(|geometry| geometry.neighbors(plot))
        .unwrap_or_default()
}
/// Hex distance from public dimensions, with the same wrap semantics as Board.
pub fn distance(o: &crate::visibility::Observation, a: PlotId, b: PlotId) -> Option<u32> {
    crate::hex::HexGeometry::new(o.width, o.height, o.wrap_x)?.distance(a, b)
}
