//! Original and planted vegetation. See `docs/environment.md#power-and-climate`.
use crate::model::UnitKind;
use crate::ids::{PlayerId, PlotId};
use crate::model::ResourceKind;
use crate::model::{Feature, Game, OriginalVegetation, Player, Plot, VegetationKind};
use crate::store::Store;

pub(crate) fn initial(feature: Option<Feature>) -> OriginalVegetation {
    match feature {
        Some(Feature::Woods | Feature::BurningWoods | Feature::BurntWoods) => {
            OriginalVegetation::Intact(VegetationKind::Woods)
        }
        Some(Feature::Rainforest | Feature::BurningRainforest | Feature::BurntRainforest) => {
            OriginalVegetation::Intact(VegetationKind::Rainforest)
        }
        Some(Feature::Marsh) => OriginalVegetation::Intact(VegetationKind::Marsh),
        _ => OriginalVegetation::Absent,
    }
}
/// Call only when creating a fresh map, never while importing snapshots.
pub(crate) fn initialize(game: &mut Game) {
    for tile in &mut game.board.plots {
        tile.original_vegetation = initial(tile.feature);
    }
}
pub(crate) fn old_growth(tile: &Plot) -> bool {
    tile.feature == Some(Feature::Woods)
        && tile.original_vegetation == OriginalVegetation::Intact(VegetationKind::Woods)
}
/// Automatic destruction and manual clearing share this history transition.
pub(crate) fn remove(tile: &mut Plot) {
    if let OriginalVegetation::Intact(kind) = tile.original_vegetation {
        tile.original_vegetation = OriginalVegetation::Removed(kind);
    }
    tile.feature = None;
}

/// The generic plot setter reports a removal even when the old feature was absent.
pub(crate) fn set_feature(game: &mut Game, plot: PlotId, feature: Option<Feature>) {
    let tile = game.board.get_mut(plot).expect("validated feature plot");
    let owner = replace_feature(tile, feature, &game.players, &mut game.systems.diplomacy);
    crate::environment::record_removed_feature(game, owner);
}

/// Apply the feature setter and return the owner of the plot at the time of the change.
pub(crate) fn replace_feature(
    tile: &mut Plot,
    feature: Option<Feature>,
    players: &Store<PlayerId, Player>,
    diplomacy: &mut crate::diplomacy::State,
) -> Option<PlayerId> {
    if tile.feature == feature {
        return None;
    }
    if let OriginalVegetation::Intact(kind) = tile.original_vegetation
        && initial(feature) != OriginalVegetation::Intact(kind)
    {
        tile.original_vegetation = OriginalVegetation::Removed(kind);
    }
    tile.feature = feature;
    crate::diplomacy::opinion::on_feature_removal(players, diplomacy, tile.owner);
    tile.owner
}
pub(crate) fn valid(tile: &Plot) -> bool {
    match tile.original_vegetation {
        OriginalVegetation::Intact(kind) => {
            initial(tile.feature) == OriginalVegetation::Intact(kind)
        }
        _ => true,
    }
}

/// Shared admission profile. Resource is the actor-revealed resource, never hidden truth.
pub(crate) fn planting(
    rules: &crate::rules::Ruleset,
    actor: crate::ids::PlayerId,
    player: &crate::model::Player,
    unit: &crate::model::Unit,
    tile: &Plot,
    resource: Option<ResourceKind>,
    ready_site: bool,
) -> Result<(), String> {
    use crate::civilization::traits::{Trait, has};
    use crate::model::Terrain;
    if unit.owner != actor
        || unit.kind != UnitKind::Builder
        || unit.hp <= 0
        || unit.charges == 0
        || unit.movement.is_empty()
        || !ready_site
    {
        return Err("a ready Builder at a visible permitted site is required".into());
    }
    if !(player
        .civics
        .contains(&crate::research::membership::CivicId::Conservation)
        || has(rules, player, Trait::NineDragonRiverDelta)
            && player
                .civics
                .contains(&crate::research::membership::CivicId::MedievalFaires))
    {
        return Err("Woods planting civic not researched".into());
    }
    if tile.owner != Some(actor)
        || tile.feature.is_some()
        || resource.is_some()
        || tile.city.is_some()
        || tile.district.is_some()
        || tile.wonder.is_some()
        || tile.improvement.is_some()
        || !matches!(
            tile.terrain,
            Terrain::Grassland | Terrain::Plains | Terrain::Tundra
        )
    {
        return Err(
            "Woods require an owned empty resource-free Grassland, Plains, or Tundra site".into(),
        );
    }
    Ok(())
}
pub(crate) fn planting_ready_site(
    game: &Game,
    actor: crate::ids::PlayerId,
    id: crate::ids::UnitId,
) -> bool {
    game.units.get(id).is_some_and(|u| {
        u.owner == actor
            && game
                .players
                .get(actor)
                .is_some_and(|p| p.visible.contains(&u.plot))
            && !crate::production::wonder_site_reserved(game, u.plot)
            && !crate::trade::is_active_trader(game, id)
            && crate::geography::natural_wonder_at(game, u.plot).is_none()
            && !crate::air::fallout_at(game, u.plot)
    })
}
