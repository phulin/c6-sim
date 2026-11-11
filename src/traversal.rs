//! Local traversal facts. Providers retain authority and knowledge policy;
//! evaluators only combine the supplied topology and surfaces.
use crate::{
    ids::PlotId,
    model::{Plot, Terrain},
};

/// Missing terrain or connection facts cannot establish a land deck edge.
pub(crate) struct LandConnection<'a> {
    pub center: Option<&'a Plot>,
    pub end: Option<&'a Plot>,
    pub endpoints: Option<[PlotId; 2]>,
}
impl LandConnection<'_> {
    pub fn connects(&self, end: PlotId) -> bool {
        self.center.is_some_and(|p| p.terrain == Terrain::Coast)
            && self.end.is_some_and(crate::query::is_passable_land)
            && self.endpoints.is_some_and(|ends| ends.contains(&end))
    }
}

/// Unknown port topology remains conditional, rather than asserting that a
/// foreign tile has no passage. Both currently admit traversal in this profile.
#[derive(Clone, Copy)]
pub(crate) enum Ports<'a> {
    Unknown,
    Unrestricted,
    Restricted(&'a [PlotId; 2]),
}
impl Ports<'_> {
    pub fn admits(self, other: PlotId) -> bool {
        match self {
            Self::Unknown | Self::Unrestricted => true,
            Self::Restricted(ports) => ports.contains(&other),
        }
    }
}

pub(crate) struct CliffEdge {
    pub present: Option<bool>,
}
impl CliffEdge {
    /// Bypass providers may perform local facility lookups; consult them only
    /// for an actual surface crossing over a disclosed or physical cliff.
    pub fn blocks(&self, from_sea: bool, to_sea: bool, bypass: impl FnOnce() -> bool) -> bool {
        from_sea != to_sea && self.present == Some(true) && !bypass()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equivalent_borrowed_connections_evaluate_identically() {
        let coast = Plot {
            terrain: Terrain::Coast,
            ..Default::default()
        };
        let land = Plot::default();
        let ends = [PlotId(1), PlotId(2)];
        let a = LandConnection {
            center: Some(&coast),
            end: Some(&land),
            endpoints: Some(ends),
        };
        let b = LandConnection {
            center: Some(&coast),
            end: Some(&land),
            endpoints: Some(ends),
        };
        for end in [PlotId(1), PlotId(2), PlotId(3)] {
            assert_eq!(a.connects(end), b.connects(end));
        }
        assert!(a.connects(PlotId(1)));
        assert!(
            !LandConnection {
                endpoints: None,
                ..a
            }
            .connects(PlotId(1))
        );
        assert!(!LandConnection { end: None, ..b }.connects(PlotId(1)));
    }
    #[test]
    fn unknown_topology_does_not_invent_a_restriction() {
        let ends = [PlotId(1), PlotId(2)];
        assert!(Ports::Unknown.admits(PlotId(3)));
        assert!(Ports::Unrestricted.admits(PlotId(3)));
        assert!(!Ports::Restricted(&ends).admits(PlotId(3)));
        assert!(Ports::Restricted(&ends).admits(PlotId(1)));
        for from in [false, true] {
            for to in [false, true] {
                assert!(!CliffEdge { present: None }.blocks(from, to, || false));
                assert_eq!(
                    CliffEdge {
                        present: Some(true),
                    }
                    .blocks(from, to, || false),
                    from != to
                );
                assert!(
                    !CliffEdge {
                        present: Some(true),
                    }
                    .blocks(from, to, || true)
                );
            }
        }
    }
    #[test]
    fn bypass_lookup_is_lazy_for_nonblocking_surface_or_topology() {
        let mut queries = 0;
        for present in [None, Some(false), Some(true)] {
            for from in [false, true] {
                for to in [false, true] {
                    let before = queries;
                    let blocked = CliffEdge { present }.blocks(from, to, || {
                        queries += 1;
                        false
                    });
                    let crossing = present == Some(true) && from != to;
                    assert_eq!(blocked, crossing);
                    assert_eq!(queries - before, usize::from(crossing));
                }
            }
        }
    }
}
