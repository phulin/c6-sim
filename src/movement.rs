//! Exact quarter-point arithmetic for the simulator's movement rules.
use crate::model::Era;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A nonnegative movement allowance, remaining budget, or cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct MovementPoints(u64);

impl MovementPoints {
    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(4);
    const MAX: u64 = i32::MAX as u64 * 4;

    pub const fn from_quarters(quarters: u64) -> Self {
        Self(if quarters > Self::MAX {
            Self::MAX
        } else {
            quarters
        })
    }

    /// Convert whole points from unit definitions and rule modifiers.
    pub fn from_whole(points: i32) -> Self {
        Self(points.max(0) as u64 * 4)
    }

    pub const fn quarters(self) -> u64 {
        self.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn with_whole_bonus(self, points: i32) -> Self {
        Self(
            self.0
                .saturating_add_signed(i64::from(points) * 4)
                .min(Self::MAX),
        )
    }

    /// Deduct up to the remaining budget for an already-admitted action.
    pub fn spend(self, cost: Self) -> Self {
        Self(self.0.saturating_sub(cost.0))
    }

    /// Only a unit with its full allowance can enter an otherwise legal tile
    /// that costs more than its remaining movement.
    pub fn can_step(self, cost: Self, allowance: Self) -> bool {
        !self.is_empty() && (cost <= self || self == allowance)
    }

    /// Scale a whole-number effect by movement, rounding down at the end.
    pub fn scaled_whole(self, multiplier: u32) -> i32 {
        (self.0.saturating_mul(u64::from(multiplier)) / 4).min(i32::MAX as u64) as i32
    }
}

// Keep existing whole-MP snapshot values readable. Binary quarters are exactly
// representable on this numeric wire boundary.
impl Serialize for MovementPoints {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.is_multiple_of(4) {
            serializer.serialize_u64(self.0 / 4)
        } else {
            serializer.serialize_f64(self.0 as f64 / 4.0)
        }
    }
}

impl<'de> Deserialize<'de> for MovementPoints {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let quarters = f64::deserialize(deserializer)? * 4.0;
        if !(0.0..=Self::MAX as f64).contains(&quarters) || quarters.fract() != 0.0 {
            return Err(serde::de::Error::custom(
                "movement must be a nonnegative multiple of 0.25",
            ));
        }
        Ok(Self(quarters as u64))
    }
}

/// Route tiers ordered by upgrade priority. Serialized IDs preserve existing
/// Railroad snapshots, whose numeric ID predates Modern roads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum RouteTier {
    #[default]
    None,
    Ancient,
    Classical,
    Industrial,
    Modern,
    Railroad,
}

impl RouteTier {
    pub fn for_era(era: Era) -> Self {
        match era {
            Era::Ancient => Self::Ancient,
            Era::Classical | Era::Medieval | Era::Renaissance => Self::Classical,
            Era::Industrial => Self::Industrial,
            _ => Self::Modern,
        }
    }

    pub fn exists(self) -> bool {
        self != Self::None
    }

    pub(crate) fn edge_cost(self, other: Self, river: bool) -> Option<MovementPoints> {
        // A mixed edge uses its slower endpoint and needs two bridge-capable
        // ends. The public descriptions specify same-tier edges.
        match self.min(other) {
            Self::None => None,
            Self::Ancient if river => Some(MovementPoints::from_whole(3)),
            Self::Ancient | Self::Classical => Some(MovementPoints::ONE),
            Self::Industrial => Some(MovementPoints::from_quarters(3)),
            Self::Modern => Some(MovementPoints::from_quarters(2)),
            Self::Railroad => Some(MovementPoints::from_quarters(1)),
        }
    }
}

impl From<RouteTier> for u8 {
    fn from(tier: RouteTier) -> Self {
        match tier {
            RouteTier::None => 0,
            RouteTier::Ancient => 1,
            RouteTier::Classical => 2,
            RouteTier::Industrial => 3,
            RouteTier::Railroad => 4,
            RouteTier::Modern => 5,
        }
    }
}

impl TryFrom<u8> for RouteTier {
    type Error = &'static str;

    fn try_from(code: u8) -> Result<Self, Self::Error> {
        match code {
            0 => Ok(Self::None),
            1 => Ok(Self::Ancient),
            2 => Ok(Self::Classical),
            3 => Ok(Self::Industrial),
            4 => Ok(Self::Railroad),
            5 => Ok(Self::Modern),
            _ => Err("unknown route tier"),
        }
    }
}

/// Shared infrastructure identity; malformed pillaged captures are unusable.
pub(crate) fn tunnel_portal(plot: &crate::model::Plot) -> bool {
    plot.terrain == crate::model::Terrain::Mountain
        && !plot.pillaged
        && plot.improvement.as_ref().is_some_and(|improvement| {
            !improvement.pillaged
                && matches!(improvement.kind.as_str(), "mountain_tunnel" | "qhapaq_nan")
        })
}

/// Profile interpretation of a mountain range: an adjacent mountain component.
/// Only improved endpoints provide access; bare intervening mountains connect
/// the range but never become destinations. Owners do not restrict the portals.
pub(crate) fn tunnel_exits<'a>(
    geometry: crate::hex::HexGeometry,
    from: crate::ids::PlotId,
    tile: impl Fn(crate::ids::PlotId) -> Option<&'a crate::model::Plot>,
) -> std::collections::BTreeSet<crate::ids::PlotId> {
    use crate::model::Terrain;
    use std::collections::BTreeSet;
    let mut visited = BTreeSet::new();
    let mut pending: Vec<_> = geometry
        .neighbors(from)
        .into_iter()
        .filter(|&id| tile(id).is_some_and(tunnel_portal))
        .collect();
    let mut exits = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        let Some(plot) = tile(id) else {
            continue;
        };
        if plot.terrain != Terrain::Mountain {
            continue;
        }
        let neighbors = geometry.neighbors(id);
        if tunnel_portal(plot) {
            exits.extend(neighbors.iter().copied().filter(|&next| {
                next != from
                    && tile(next).is_some_and(|p| {
                        !matches!(
                            p.terrain,
                            Terrain::Mountain | Terrain::Coast | Terrain::Ocean
                        )
                    })
            }));
        }
        pending.extend(neighbors.into_iter().filter(|&next| {
            !visited.contains(&next) && tile(next).is_some_and(|p| p.terrain == Terrain::Mountain)
        }));
    }
    exits
}
