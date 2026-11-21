//! Local candidate selection before full observation-based combat admission.
use super::super::{
    Observation as TacticsView,
    combat_assessment::{ModeAssessment, observed_enemy},
};
use crate::{
    engine::AttackTarget,
    fortifications::FortifiedSiteView,
    geography::Sight,
    hex::HexGeometry,
    ids::{CityId, DistrictId, PlayerId, PlotId, UnitId},
    visibility::{CityView, Observation, UnitView},
};

#[derive(Clone, Copy)]
enum Candidate<'a> {
    Unit(UnitId, &'a UnitView),
    City(CityId, &'a CityView),
    District(DistrictId, &'a FortifiedSiteView),
}
impl<'a> Candidate<'a> {
    fn visible_enemy_plot(self, o: &Observation) -> Option<PlotId> {
        let (plot, owner): (PlotId, PlayerId) = match self {
            Self::Unit(_, unit) => (unit.plot, unit.owner),
            Self::City(_, city) => (city.plot, city.owner),
            Self::District(_, site) => (site.plot, site.owner),
        };
        (observed_enemy(o, owner) && o.visible.contains(&plot)).then_some(plot)
    }
    fn assess(
        self,
        mode: &ModeAssessment<'_, 'a>,
        visit: &mut impl FnMut(AttackTarget, Result<Sight, &'static str>),
    ) {
        match self {
            Self::Unit(id, unit) => visit(AttackTarget::Unit(id), mode.observed_unit(unit)),
            Self::City(id, city) => visit(AttackTarget::City(id), mode.observed_city(city)),
            Self::District(id, site) => visit(AttackTarget::District(id), mode.observed_site(site)),
        }
    }
}

fn candidates<'a>(
    o: &'a Observation,
    tactics: &'a TacticsView,
) -> impl Iterator<Item = Candidate<'a>> {
    o.units
        .iter()
        .map(|(id, view)| Candidate::Unit(*id, view))
        .chain(o.cities.iter().map(|(id, view)| Candidate::City(*id, view)))
        .chain(
            tactics
                .fortified_sites
                .iter()
                .map(|(id, view)| Candidate::District(*id, view)),
        )
}

type Ranked<'a> = (usize, Candidate<'a>);
type PlotEntry<'a> = (PlotId, Ranked<'a>);

pub(super) struct Targets<'a> {
    o: &'a Observation,
    tactics: &'a TacticsView,
    by_plot: Option<Vec<PlotEntry<'a>>>,
    local: Vec<Ranked<'a>>,
}
impl<'a> Targets<'a> {
    pub(super) fn new(o: &'a Observation, tactics: &'a TacticsView) -> Self {
        Self {
            o,
            tactics,
            by_plot: None,
            local: Vec::new(),
        }
    }

    pub(super) fn visit(
        &mut self,
        from: PlotId,
        mode: &ModeAssessment<'_, 'a>,
        mut visit: impl FnMut(AttackTarget, Result<Sight, &'static str>),
    ) {
        let o = self.o;
        let tactics = self.tactics;
        if o.units.len() + o.cities.len() + tactics.fortified_sites.len() >= 32 {
            let by_plot = self.by_plot.get_or_insert_with(|| {
                let mut entries: Vec<_> = candidates(o, tactics)
                    .enumerate()
                    .filter_map(|(rank, c)| c.visible_enemy_plot(o).map(|plot| (plot, (rank, c))))
                    .collect();
                entries.sort_unstable_by_key(|&(plot, _)| plot);
                entries
            });
            if by_plot.is_empty() {
                return;
            }
            let range = mode.max_target_distance();
            // Prefer a linear scan when the range could require many row lookups.
            if u64::from(range) * 2 + 1 <= (by_plot.len() / 2) as u64 {
                self.local.clear();
                collect_local(o, by_plot, from, range, &mut self.local);
                // Imported observations can have unsorted or duplicate IDs.
                self.local.sort_unstable_by_key(|&(rank, _)| rank);
                for &(_, c) in &self.local {
                    c.assess(mode, &mut visit);
                }
                return;
            }
        }
        for c in candidates(o, tactics) {
            if c.visible_enemy_plot(o).is_some() {
                c.assess(mode, &mut visit);
            }
        }
    }
}

fn collect_local<'a>(
    o: &Observation,
    by_plot: &[PlotEntry<'a>],
    from: PlotId,
    range: u32,
    local: &mut Vec<Ranked<'a>>,
) {
    let Some(center) = HexGeometry::new(o.width, o.height, o.wrap_x).and_then(|g| g.hex(from))
    else {
        return;
    };
    let width = i64::from(o.width);
    let radius = i64::from(range);
    let center_row = i64::from(center.r);
    let first_row = (center_row - radius).max(0);
    let last_row = (center_row + radius).min(i64::from(o.height) - 1);
    for row in first_row..=last_row {
        let dr = row - center_row;
        // A hex within the radius satisfies both |dq| <= radius and |dq + dr| <= radius.
        // Normalize the columns from those axial bounds. This includes every shift used
        // by HexGeometry::distance, and the assessment rechecks actual wrapped distance.
        let column = i64::from(center.q) + row / 2;
        let first = column + (-radius).max(-radius - dr);
        let last = column + radius.min(radius - dr);
        let mut collect = |start: i64, end: i64| {
            let start = PlotId((row * width + start) as u32);
            let end = PlotId((row * width + end) as u32);
            let at = by_plot.partition_point(|&(plot, _)| plot < start);
            local.extend(
                by_plot[at..]
                    .iter()
                    .take_while(|&&(plot, _)| plot <= end)
                    .map(|&(_, entry)| entry),
            );
        };
        if o.wrap_x {
            let length = (last - first + 1).min(width);
            let start = first.rem_euclid(width);
            let end = start + length - 1;
            collect(start, end.min(width - 1));
            if end >= width {
                collect(0, end - width);
            }
        } else if first < width && last >= 0 {
            collect(first.max(0), last.min(width - 1));
        }
    }
}
