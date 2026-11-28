use super::{DisasterKind, Event, damage_improvement};
use crate::model::UnitKind;
use crate::{
    civilization::{ContentAccess, ReplacementIndex},
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Player, PlayerKind, Plot},
    query,
    rules::{Domain, Ruleset, UnitAcquisition, UnitClass},
    unit_economy::availability_with_content,
};

pub fn has_meteor_site(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .hazards
        .get(&plot)
        .is_some_and(|h| h.meteor_site)
}

pub(super) fn impact_eligible(game: &Game, plot: PlotId, tile: &Plot) -> bool {
    query::is_passable_land(tile)
        && tile.owner.is_none()
        && tile.city.is_none()
        && tile.district.is_none()
        && tile.wonder.is_none()
        && game
            .systems
            .environment
            .hazards
            .get(&plot)
            .is_none_or(|h| !h.meteor_site && !h.submerged)
        && !game.world.camps.contains_key(&plot)
        && !game.world.wonder_sites.contains_key(&plot)
        && !game.systems.npc.villages.contains(&plot)
        && crate::geography::natural_wonder_at(game, plot).is_none()
}

pub(super) fn resolve(game: &mut Game, plot: PlotId, severity: u32) {
    if !game
        .board
        .get(plot)
        .is_some_and(|tile| impact_eligible(game, plot, tile))
    {
        return;
    }
    if damage_improvement(game, plot, true) {
        crate::resources::note_luxury_plot_change(game, plot);
    }
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .meteor_site = true;
    game.systems.environment.events.push(Event::Disaster {
        turn: game.turn,
        kind: DisasterKind::MeteorShower,
        epicenter: plot,
        severity,
        affected: vec![plot],
        river: None,
    });
}

fn strongest_cavalry(rules: &Ruleset, player: &Player) -> Option<UnitKind> {
    let replacements = ReplacementIndex::new(rules, player);
    let content = ContentAccess::with_replacements(rules, player, &replacements);
    rules
        .units
        .iter()
        .filter(|(_, def)| def.class == UnitClass::HeavyCavalry && def.domain == Domain::Land)
        .filter(|(kind, def)| {
            let available = availability_with_content(&content, *kind).expect("unit definition");
            available.can_train()
                || *kind == UnitKind::HeavyChariot
                    && def.requirements.technology
                        == Some(crate::research::membership::TechnologyId::Wheel)
                    && def
                        .requirements
                        .civic
                        .as_ref()
                        .is_none_or(|civic| player.civics.contains(civic))
                    && available.acquisition == UnitAcquisition::Trainable
                    && available.owned_identity
                    && !available.hard_obsolete
        })
        .max_by_key(|(kind, def)| (def.melee, *kind))
        .map(|(kind, _)| kind)
}

/// Entry and territorial claims redeem only after the unit and its placement
/// have both been determined. A blocked reward leaves the site available.
pub(crate) fn collect_meteor_site(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plot: PlotId,
) -> Option<String> {
    if !has_meteor_site(game, plot)
        || !game
            .board
            .get(plot)?
            .owner
            .is_none_or(|owner| owner == actor)
    {
        return None;
    }
    let player = game.players.get(actor)?;
    if !player.alive || !matches!(player.kind, PlayerKind::Major | PlayerKind::CityState) {
        return None;
    }
    let city = player
        .cities
        .iter()
        .filter_map(|&id| {
            let city = game.cities.get(id).filter(|city| city.owner == actor)?;
            Some((game.board.distance(city.plot, plot)?, id))
        })
        .min()?
        .1;
    let kind = strongest_cavalry(rules, player)?;
    let deployment = query::deployment_plot(rules, game, city, kind)?;
    let unit = crate::engine::create_unit_in_city(rules, game, actor, kind, deployment, city);
    game.systems
        .civilization
        .units
        .entry(unit)
        .or_default()
        .resource_exempt = true;
    game.systems
        .environment
        .hazards
        .get_mut(&plot)
        .expect("assessed Meteor Site")
        .meteor_site = false;
    Some(format!("Meteor Site granted {}", rules.units[kind].name))
}

pub(crate) fn collect_meteor_site_on_entry(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    plot: PlotId,
    embarked: bool,
) -> Option<String> {
    if embarked || !has_meteor_site(game, plot) {
        return None;
    }
    let unit = game.units.get(id)?;
    if rules.units.get(unit.kind)?.domain != Domain::Land {
        return None;
    }
    collect_meteor_site(rules, game, unit.owner, plot)
}
