//! Bounded city-founding permission for owned founders at their current sites.
//!
//! Permission can depend on an unseen city, like the public Found City button.
//! It reveals neither the identity nor the location of that obstruction.
use crate::{
    hex::Hex,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Feature, Game, Player, PlayerKind, Plot, Terrain},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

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
            Self::PlayerKind => {
                "only major civilizations and eligible City-States may found cities"
            }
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

pub(crate) fn player_can_found(rules: &Ruleset, game: &Game, player: &Player) -> bool {
    player.kind == PlayerKind::Major
        || (player.kind == PlayerKind::CityState
            && crate::setup::city_states_start_with_settler(rules, game.world.start_era)
            && player.cities.is_empty()
            && player.capital_identity.is_none())
}

/// Applies to training and purchase. Existing Settlers and awarded units follow their own rules.
pub(crate) fn check_settler_recruitment(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    definition: Option<&crate::rules::UnitDef>,
) -> Result<(), &'static str> {
    use crate::modifier::recipient::PlayerModifier;

    if definition.is_some_and(|definition| definition.can_found)
        && crate::ordinary_content::active_player_policy_modifiers(rules, game, actor)
            .any(|modifier| *modifier == PlayerModifier::SettlerRecruitmentProhibited)
    {
        return Err("current policy forbids recruiting Settlers");
    }
    Ok(())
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
    let u = game
        .units
        .get(unit)
        .filter(|u| u.owner == actor && rules.units.get(u.kind).is_some_and(|d| d.can_found))?;
    let blocker = if crate::ordinary_content::city_founding_prohibited(rules, game, actor) {
        Some(Blocker::Policy)
    } else if !player_can_found(rules, game, p) {
        Some(Blocker::PlayerKind)
    } else if u.hp <= 0 || crate::trade::is_active_trader(game, unit) {
        Some(Blocker::UnitUnavailable)
    } else if u.movement.is_empty() {
        Some(Blocker::NoMovement)
    } else if crate::geography::natural_wonder_at(game, u.plot).is_some() {
        Some(Blocker::NaturalWonder)
    } else if let Some(tile) = game.board.get(u.plot) {
        if tile.feature.is_some_and(Feature::is_fire_affected) {
            Some(Blocker::ForestFire)
        } else if matches!(
            tile.terrain,
            Terrain::Mountain | Terrain::Ocean | Terrain::Coast
        ) || district_site(game, u.plot, tile)
            || (tile.feature == Some(Feature::Oasis))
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

fn district_site(game: &Game, plot: PlotId, tile: &Plot) -> bool {
    tile.city.is_some()
        || tile.district.is_some()
        || tile.wonder.is_some()
        || crate::production::wonder_site_reserved(game, plot)
}

pub(crate) fn hic_sunt_dracones_population_bonus(
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
) -> u32 {
    let overseas = crate::geography::city_home_continent(game, actor)
        .zip(crate::geography::continent(game, plot))
        .is_some_and(|(home, site)| home != site);
    3 * u32::from(
        overseas
            && crate::environment::golden_dedication(
                game,
                actor,
                crate::environment::Dedication::HicSuntDracones,
            ),
    )
}

/// Claim the ordered first ring, then use the culture-border pick for each gap.
pub(crate) fn claim_stock_territory(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    donors: &mut BTreeSet<CityId>,
    events: &mut Vec<String>,
) {
    let city_state = game.cities.get(city).unwrap();
    let owner = city_state.owner;
    let player = game.players.get(owner).unwrap();
    let base: u32 = match player.kind {
        PlayerKind::Major => 6 + game.world.start_era.city(false).extra_tiles,
        PlayerKind::CityState => 5,
        PlayerKind::FreeCities | PlayerKind::Barbarian => 0,
    };
    let mut remaining =
        base.saturating_add(crate::civilization::founding_extra_tiles(rules, player));
    let geometry = game.board.geometry();
    let center = geometry.hex(city_state.plot).unwrap();
    for (dq, dr) in [(0, 1), (-1, 0), (1, -1), (0, -1), (1, 0), (-1, 1)] {
        let Some(plot) = geometry.id_at(Hex {
            q: center.q + dq,
            r: center.r + dr,
        }) else {
            continue;
        };
        let tile = game.board.get(plot).unwrap();
        if let Some(previous_owner) = tile.owner {
            if previous_owner != owner || district_site(game, plot, tile) {
                continue;
            }
            crate::lifecycle::take_founding_plot(game, city, plot, donors);
        }
        crate::city_economy::claim_founding_plot(rules, game, city, plot, events);
        remaining = remaining.saturating_sub(1);
    }
    for _ in 0..remaining {
        let Some(plot) = crate::city_economy::draw_border_tile(rules, game, city) else {
            break;
        };
        crate::city_economy::claim_founding_plot(rules, game, city, plot, events);
    }
}
