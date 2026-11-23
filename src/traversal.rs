//! Local traversal facts. Providers retain authority and knowledge policy;
//! evaluators only combine the supplied topology and surfaces.
use crate::ids::PlotId;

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
