//! Bounded city-founding permission for owned founders at their current sites.
//!
//! Permission can depend on an unseen city, like the public Found City button.
//! It reveals neither the identity nor the location of that obstruction.
use crate::{
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, PlayerKind, Terrain},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Blocker {
    Policy,
    PlayerKind,
    UnitUnavailable,
    NoMovement,
    NaturalWonder,
    Fallout,
    ForestFire,
    FeatureClearingBanned,
    InvalidLocation,
    CitySpacing,
}
impl Blocker {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::Policy => "current policy forbids founding",
            Self::PlayerKind => "only major civilizations may found cities",
            Self::UnitUnavailable => "unit cannot found a city",
            Self::NoMovement => "unit cannot found a city without movement",
            Self::NaturalWonder => "natural wonder cannot host a city",
            Self::Fallout => "clean fallout before founding",
            Self::ForestFire => "wait for vegetation to regrow before founding",
            Self::FeatureClearingBanned => "feature clearing banned by World Congress",
            Self::InvalidLocation => "invalid city location",
            Self::CitySpacing => {
                "cities must be four hexes apart on one landmass, three across water"
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assessment {
    pub plot: PlotId,
    pub blocker: Option<Blocker>,
}
impl Assessment {
    pub fn allowed_at(self, plot: PlotId) -> bool {
        self.plot == plot && self.blocker.is_none()
    }
}

/// Only an owned unit capable of founding receives a permission fact. There is
/// deliberately no observation API for testing arbitrary remote plots.
pub(crate) fn assess(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
) -> Option<Assessment> {
    let p = game.players.get(actor)?;
    let u = game.units.get(unit).filter(|u| {
        u.owner == actor
            && rules
                .units
                .get(u.kind.as_str())
                .is_some_and(|d| d.can_found)
    })?;
    let blocker = if crate::ordinary_content::no_settlers(rules, game, actor) {
        Some(Blocker::Policy)
    } else if p.kind != PlayerKind::Major {
        Some(Blocker::PlayerKind)
    } else if crate::tactics::unit_pending(game, unit) || crate::trade::is_active_trader(game, unit)
    {
        Some(Blocker::UnitUnavailable)
    } else if u.movement.is_empty() {
        Some(Blocker::NoMovement)
    } else if crate::geography::natural_wonder_at(game, u.plot).is_some() {
        Some(Blocker::NaturalWonder)
    } else if crate::air::fallout_at(game, u.plot) {
        Some(Blocker::Fallout)
    } else if let Some(tile) = game.board.get(u.plot) {
        if tile
            .feature
            .is_some_and(crate::model::Feature::is_fire_affected)
        {
            Some(Blocker::ForestFire)
        } else if tile
            .feature
            .is_some_and(|f| !crate::congress::feature_clear_allowed(game, f))
        {
            Some(Blocker::FeatureClearingBanned)
        } else if matches!(
            tile.terrain,
            Terrain::Mountain | Terrain::Ocean | Terrain::Coast
        ) || tile.city.is_some()
            || tile.district.is_some()
            || tile.wonder.is_some()
            || crate::production::wonder_site_reserved(game, u.plot)
            || crate::culture::protected_plot(game, u.plot)
            || tile.owner.is_some_and(|owner| owner != actor)
        {
            Some(Blocker::InvalidLocation)
        } else if spacing_blocked(game, u.plot) {
            Some(Blocker::CitySpacing)
        } else {
            None
        }
    } else {
        Some(Blocker::InvalidLocation)
    };
    Some(Assessment {
        plot: u.plot,
        blocker,
    })
}

// Connectivity includes mountains and ignores continent IDs, borders and paths.
fn spacing_blocked(game: &Game, site: PlotId) -> bool {
    let mut at_three = std::collections::BTreeSet::new();
    for (_, city) in game.cities.iter() {
        match game.board.distance(site, city.plot) {
            None | Some(0..=2) => return true,
            Some(3) => {
                at_three.insert(city.plot);
            }
            Some(_) => {}
        }
    }
    if at_three.is_empty() {
        return false;
    }
    let mut seen = std::collections::BTreeSet::from([site]);
    let mut pending = std::collections::VecDeque::from([site]);
    while let Some(plot) = pending.pop_front() {
        if at_three.contains(&plot) {
            return true;
        }
        for next in game.board.neighbors(plot) {
            if game
                .board
                .get(next)
                .is_some_and(|tile| !matches!(tile.terrain, Terrain::Coast | Terrain::Ocean))
                && seen.insert(next)
            {
                pending.push_back(next);
            }
        }
    }
    false
}
