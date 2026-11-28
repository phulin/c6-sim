use super::*;
use crate::model::DistrictKind;
use crate::query::construction::{
    stock_enemy_occupies, stock_late_land_training_available, stock_recruitment_formation_occupies,
    stock_recruitment_slot_free, stock_recruitment_terrain, truth_unit_recruitment,
};

pub(super) fn stock_purchase_plot(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    state: &City,
    kind: PurchaseKind,
) -> Result<Option<PlotId>, &'static str> {
    let definition = rules
        .units
        .get(kind.key())
        .ok_or("unsupported religious unit")?;
    if !stock_late_land_training_available(rules, game, state, definition) {
        return Err(
            "unit requires a recruiting site without enemy occupation, pillage, or fallout",
        );
    }
    let mut preflight = None;
    let mut factory = None;
    for district in state
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
    {
        if district_is(rules, district.kind, DistrictKind::HolySite)
            && crate::production::district_operational(district)
            && !stock_enemy_occupies(rules, game, state.owner, district.plot, |_| true)
        {
            preflight = Some(district.plot);
            if !crate::air::fallout_at(game, district.plot) {
                factory = Some(district.plot);
            }
        }
    }
    let free = |plot| stock_recruitment_slot_free(rules, game, plot, definition);
    if !preflight.is_some_and(free) && !free(state.plot) {
        return Err("no room for purchased unit");
    }

    let plot = if let Some(site) = factory {
        // An occupied Holy Site overrides an Encampment with the City Center.
        Some(
            if stock_recruitment_formation_occupies(rules, game, site, definition) {
                state.plot
            } else {
                site
            },
        )
    } else if kind == PurchaseKind::WarriorMonk {
        truth_unit_recruitment(rules, game, city, kind.key()).map(|site| site.plot)
    } else {
        Some(state.plot)
    };
    Ok(plot.filter(|&plot| {
        stock_recruitment_terrain(game, plot, definition.domain)
            && game.board.get(plot).is_some_and(|tile| {
                tile.owner.is_none_or(|owner| {
                    owner == state.owner
                        || crate::systems::is_at_war(game, state.owner, owner)
                        || crate::diplomacy::has_open_borders(rules, game, owner, state.owner)
                        || crate::query::movement::ignores_closed_borders(
                            kind.key(),
                            definition.class,
                        )
                })
            })
    }))
}
