//! Persistent physical wonder footprints; ProductionBank alone owns invested work.
use super::ConstructionStatus;
use crate::{
    ids::{CityId, PlotId},
    model::{Feature, Game, Production, WonderKind, WonderLayout, WonderSite},
    rules::{ResourceClass, Ruleset, WonderDef},
};

pub fn wonder_layout(game: &Game, plot: PlotId) -> Option<&WonderLayout> {
    game.world.wonder_sites.get(&plot).map(|site| &site.layout)
}

pub fn wonder_site_reserved(game: &Game, plot: PlotId) -> bool {
    game.world.wonder_sites.contains_key(&plot)
}

pub(crate) fn pillaged_wonder_at(game: &Game, city: CityId, plot: PlotId) -> Option<&WonderKind> {
    let state = game.cities.get(city)?;
    let tile = game.board.get(plot)?;
    if tile.owner != Some(state.owner) || !state.territory.contains(&plot) {
        return None;
    }
    let kind = tile.wonder.as_ref()?;
    if game.world.wonders.get(kind) != Some(&city)
        || !game.world.pillaged_wonders.contains(kind)
        || game.world.wonder_sites.get(&plot).is_some_and(|site| {
            site.city != city || site.kind != *kind || site.status != ConstructionStatus::Complete
        })
    {
        return None;
    }
    Some(kind)
}

pub(crate) fn pillaged_wonder_plots(
    game: &Game,
    city: CityId,
) -> impl Iterator<Item = PlotId> + '_ {
    game.cities
        .get(city)
        .filter(|_| !game.world.pillaged_wonders.is_empty())
        .into_iter()
        .flat_map(|state| state.territory.iter().copied())
        .filter(move |&plot| pillaged_wonder_at(game, city, plot).is_some())
}

pub(crate) fn pillage_wonder(rules: &Ruleset, game: &mut Game, kind: WonderKind) {
    let Some(city) = game.world.operational_wonder(&kind) else {
        return;
    };
    let owner = game.cities.get(city).unwrap().owner;
    let slots = crate::ordinary_content::policy_slots(rules, game, owner).ok();
    crate::ordinary_content::detach_wonder_policy_slot_grants(rules, game, owner, &kind);
    let changes_power = crate::environment::wonder_changes_free_power(rules, &kind);
    game.world.pillaged_wonders.insert(kind);
    crate::government::slots_changed(rules, game, owner, slots, false);
    if changes_power {
        crate::environment::refresh_owner_free_power(rules, game, owner);
    }
}

pub(crate) fn repair_wonder(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    let kind = game
        .board
        .get(plot)
        .and_then(|tile| tile.wonder.clone())
        .expect("validated repair Wonder");
    let city = game.world.wonders[&kind];
    let owner = game.cities.get(city).unwrap().owner;
    let slots = crate::ordinary_content::policy_slots(rules, game, owner).ok();
    crate::ordinary_content::register_wonder_policy_slot_grants(rules, game, owner, &kind);
    game.world.pillaged_wonders.remove(&kind);
    crate::government::slots_changed(rules, game, owner, slots, false);
    if crate::environment::wonder_changes_free_power(rules, &kind) {
        crate::environment::refresh_owner_free_power(rules, game, owner);
    }
}

/// Retention belongs to the installed definition, including custom content.
/// Floodplains and other non-clearable features remain independently of vegetation.
pub fn wonder_preserves_feature(rules: &Ruleset, kind: &str, feature: Option<Feature>) -> bool {
    preserves_feature(rules.wonders.get(kind), feature)
}

pub(super) fn preserves_feature(definition: Option<&WonderDef>, feature: Option<Feature>) -> bool {
    feature.is_some_and(|feature| {
        crate::feature_removal::definition(feature).is_none()
            || definition.is_some_and(|definition| {
                definition.effects.contains(
                    &crate::ordinary_content::WonderEffect::PreserveFeature(feature),
                )
            })
    })
}

pub(crate) fn place_wonder(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    kind: &WonderKind,
    plot: PlotId,
    layout: &WonderLayout,
    preserve_feature: bool,
) {
    let admitted_feature = game.board.get(plot).expect("validated wonder plot").feature;
    let site = WonderSite {
        city,
        kind: kind.clone(),
        layout: layout.clone(),
        status: ConstructionStatus::Placed,
        admitted_feature,
    };
    let owner = game.cities.get(city).unwrap().owner;
    game.register_wonder_district(owner, plot);
    assert!(
        game.world.wonder_sites.insert(plot, site).is_none(),
        "validated unoccupied wonder site"
    );
    let road = crate::RouteTier::for_era(game.players.get(owner).unwrap().era);
    if !preserve_feature {
        crate::vegetation::set_feature(game, plot, None);
    }
    crate::movement::portals::detach(rules, game, plot);
    game.remove_improvement(plot);
    let tile = game.board.get_mut(plot).unwrap();
    if !crate::query::is_water(tile) {
        tile.upgrade_route(road);
    }
    if tile.resource.as_deref().is_some_and(|key| {
        rules
            .resources
            .get(key)
            .is_some_and(|r| r.class == ResourceClass::Bonus)
    }) {
        tile.resource = None;
    }
    crate::resources::note_luxury_plot_change(game, plot);
    crate::resources::reconcile_luxury_amenities(rules, game);
    crate::environment::refresh_city_free_power(rules, game, city);
    crate::city_economy::assign_citizens(rules, game, city);
}

/// Grants share the same placement effects; an existing reservation is never cleared twice.
pub(crate) fn complete_wonder_site(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    kind: &WonderKind,
    plot: PlotId,
    layout: &WonderLayout,
) {
    if !game.world.wonder_sites.contains_key(&plot) {
        let feature = game.board.get(plot).expect("validated wonder plot").feature;
        let preserve_feature = wonder_preserves_feature(rules, kind, feature);
        place_wonder(rules, game, city, kind, plot, layout, preserve_feature);
    }
    let site = game.world.wonder_sites.get_mut(&plot).unwrap();
    assert!(
        site.city == city && site.kind == *kind && site.layout == *layout,
        "validated wonder completion site"
    );
    site.kind = kind.clone();
    site.status = ConstructionStatus::Complete;
    game.board.get_mut(plot).unwrap().wonder = Some(kind.clone());
    crate::resources::note_luxury_plot_change(game, plot);
}

/// Destruction removes a physical footprint and its matching commitment. Historical
/// completed-wonder grant claims live elsewhere and are deliberately preserved.
pub fn wonder_site_removed(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    let completed = match game.world.wonder_sites.get(&plot) {
        Some(site) if site.status == ConstructionStatus::Complete => {
            Some((site.kind.clone(), site.city))
        }
        None => game.board.get(plot).and_then(|tile| {
            let kind = tile.wonder.as_ref()?;
            Some((kind.clone(), *game.world.wonders.get(kind)?))
        }),
        _ => None,
    };
    if let Some((kind, city)) = &completed
        && game.world.operational_wonder(kind).is_some()
        && let Some(city) = game.cities.get(*city)
    {
        crate::ordinary_content::detach_wonder_policy_slot_grants(rules, game, city.owner, kind);
    }
    remove_wonder_site(game, plot);
    if let Some((kind, city)) = completed {
        let repair = Production::Repair(crate::tactics::RepairTarget::Wonder(plot));
        super::cancel_damaged_orders(rules, game, city, |item| item == &repair);
        game.world.wonders.remove(&kind);
        game.world.pillaged_wonders.remove(&kind);
        if let Some(tile) = game.board.get_mut(plot) {
            tile.wonder = None;
        }
        crate::resources::note_luxury_plot_change(game, plot);
    }
}

pub(crate) fn placed_wonder_site_removed(game: &mut Game, plot: PlotId) {
    assert!(
        game.world
            .wonder_sites
            .get(&plot)
            .is_none_or(|site| site.status == ConstructionStatus::Placed),
        "completed Wonder removal requires rules"
    );
    remove_wonder_site(game, plot);
}

fn remove_wonder_site(game: &mut Game, plot: PlotId) {
    if let Some(site) = game.world.wonder_sites.get(&plot) {
        game.forget_wonder_district(site.city, plot);
    }
    let Some(site) = game.world.wonder_sites.remove(&plot) else {
        return;
    };
    let item = Production::Wonder {
        kind: site.kind.clone(),
        plot,
        layout: site.layout.clone(),
    };
    if let Some(c) = game.cities.get_mut(site.city) {
        c.production_bank.remove(&item);
        c.production_bank.queue.retain(|queued| queued != &item);
        if c.production.as_ref() == Some(&item) {
            c.production = None;
            c.production_bank.explicit_wonder_front = None;
        }
    }
    if let WonderLayout::Canal(plan) = &site.layout {
        crate::canals::release_plan(game, site.city, plan);
    }
}

/// The caller owns order removal and destruction of any incomplete Canal districts.
pub(super) fn remove_placed_wonder_marker(game: &mut Game, plot: PlotId) {
    if let Some(site) = game
        .world
        .wonder_sites
        .get(&plot)
        .filter(|site| site.status == ConstructionStatus::Placed)
    {
        game.forget_wonder_district(site.city, plot);
        game.world.wonder_sites.remove(&plot);
    }
}

pub(crate) fn validate_wonder_sites(rules: &Ruleset, game: &Game) -> Result<(), String> {
    if !game
        .world
        .pillaged_wonders
        .iter()
        .all(|kind| game.world.wonders.contains_key(kind))
    {
        return Err("pillaged Wonder is missing its completed claim".into());
    }
    // Ordinary legacy setup fixtures can describe a completed SinglePlot wonder
    // with the existing board/world indexes. Transport capabilities also require
    // their typed physical connection; terrain and completion alone are insufficient.
    for (index, tile) in game.board.plots.iter().enumerate() {
        if let Some(kind) = &tile.wonder
            && rules.wonders.get(kind.as_str()).is_some_and(|definition| {
                definition
                    .effects
                    .contains(&crate::ordinary_content::WonderEffect::Canals)
            })
        {
            let plot = PlotId(index as u32);
            if !game.world.wonder_sites.get(&plot).is_some_and(|site| {
                site.kind == *kind
                    && site.status == ConstructionStatus::Complete
                    && game.world.wonders.get(kind) == Some(&site.city)
                    && matches!(&site.layout, WonderLayout::Canal(_))
            }) {
                return Err(
                    "completed transport wonder is missing its physical Canal layout".into(),
                );
            }
        }
    }
    for (&plot, site) in &game.world.wonder_sites {
        let c = game
            .cities
            .get(site.city)
            .ok_or("wonder site city missing")?;
        let tile = game.board.get(plot).ok_or("wonder site plot missing")?;
        if !rules.wonders.contains_key(site.kind.as_str())
            || !c.territory.contains(&plot)
            || tile.owner != Some(c.owner)
            || tile.city.is_some()
            || tile.district.is_some()
            || tile.improvement.is_some()
        {
            return Err("invalid physical wonder site".into());
        }
        let target = Production::Wonder {
            kind: site.kind.clone(),
            plot,
            layout: site.layout.clone(),
        };
        match site.status {
            ConstructionStatus::Placed => {
                if tile.wonder.is_some() || c.production_bank.investment(&target).is_none() {
                    return Err("unfinished wonder has inconsistent production state".into());
                }
            }
            ConstructionStatus::Complete => {
                if tile.wonder.as_ref() != Some(&site.kind)
                    || game.world.wonders.get(&site.kind) != Some(&site.city)
                    || c.production_bank.investment(&target).is_some()
                {
                    return Err("completed wonder has inconsistent site indexes".into());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{City, PlayerKind, Terrain},
        setup::{GameConfig, new_game},
    };

    #[test]
    fn stock_capture_discards_unfinished_wonder_and_raze_destroys_restarted_site() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        let owner = game.active_player;
        let recipient = game
            .players
            .iter()
            .find(|(id, p)| *id != owner && p.kind == PlayerKind::Major)
            .unwrap()
            .0;
        let plot = game
            .players
            .get(owner)
            .unwrap()
            .units
            .iter()
            .find_map(|id| game.units.get(*id).map(|u| u.plot))
            .unwrap();
        let site_plot = game.board.neighbors(plot)[0];
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population: 1,
            hp: 200,
            territory: [plot, site_plot].into(),
            ..Default::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(city);
        for p in [plot, site_plot] {
            game.board.get_mut(p).unwrap().owner = Some(owner);
        }
        let tile = game.board.get_mut(site_plot).unwrap();
        tile.terrain = Terrain::Desert;
        tile.hills = false;
        tile.feature = None;
        tile.resource = None;
        tile.improvement = None;
        game.players
            .get_mut(owner)
            .unwrap()
            .technologies
            .insert("masonry".into());
        let target = Production::Wonder {
            kind: "pyramids".into(),
            plot: site_plot,
            layout: WonderLayout::SinglePlot,
        };
        super::super::select(&rules, &mut game, city, target.clone()).unwrap();
        super::super::add(&rules, &mut game, city, 100).unwrap();
        assert_eq!(
            game.cities
                .get(city)
                .unwrap()
                .production_bank
                .invested(&target),
            100
        );
        assert_eq!(game.world.wonder_sites[&site_plot].city, city);

        crate::lifecycle::transfer_city(&rules, &mut game, city, recipient).unwrap();
        let captured = game.cities.get(city).unwrap();
        assert!(captured.production.is_none());
        assert!(captured.production_bank.investment(&target).is_none());
        assert!(!game.world.wonder_sites.contains_key(&site_plot));

        game.players
            .get_mut(recipient)
            .unwrap()
            .technologies
            .insert("masonry".into());
        super::super::select(&rules, &mut game, city, target).unwrap();
        super::super::add(&rules, &mut game, city, 50).unwrap();
        assert_eq!(game.world.wonder_sites[&site_plot].city, city);
        crate::lifecycle::raze_city(&rules, &mut game, city).unwrap();
        assert!(!game.world.wonder_sites.contains_key(&site_plot));
        assert!(!game.cities.contains(city));
    }
}
