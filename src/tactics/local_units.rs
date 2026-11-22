use crate::{
    ids::{PlotId, UnitId},
    visibility::UnitView,
};
use std::cell::OnceCell;

type UnitEntry = (UnitId, UnitView);
// The rank refers to a position in the observation, which may repeat unit IDs.
type PlotRank = (PlotId, usize);

pub(in crate::tactics) struct LocalUnits<'a> {
    units: &'a [UnitEntry],
    by_plot: OnceCell<Vec<PlotRank>>,
}

pub(in crate::tactics) struct Candidates<'a, 'b> {
    units: &'a [UnitEntry],
    ranks: Option<&'b [PlotRank]>,
}

impl Candidates<'_, '_> {
    pub(in crate::tactics) fn iter(&self) -> impl Iterator<Item = &UnitEntry> {
        let all = if self.ranks.is_none() {
            self.units
        } else {
            &[]
        };
        all.iter().chain(
            self.ranks
                .unwrap_or_default()
                .iter()
                .map(|&(_, rank)| &self.units[rank]),
        )
    }
}

impl<'a> LocalUnits<'a> {
    pub(in crate::tactics) fn new(units: &'a [UnitEntry]) -> Self {
        Self {
            units,
            by_plot: OnceCell::new(),
        }
    }

    fn index(&self) -> Option<&[PlotRank]> {
        // Small observations are cheaper to scan directly.
        (self.units.len() >= 32).then(|| {
            self.by_plot
                .get_or_init(|| {
                    let mut index = Vec::with_capacity(self.units.len());
                    for (rank, (_, unit)) in self.units.iter().enumerate() {
                        index.push((unit.plot, rank));
                        // Escort and formation use the owned position. Imported
                        // observations may have different public and owned plots.
                        if let Some(owned) = &unit.owned
                            && owned.plot != unit.plot
                        {
                            index.push((owned.plot, rank));
                        }
                    }
                    index.sort_unstable();
                    index
                })
                .as_slice()
        })
    }

    pub(in crate::tactics) fn at(&self, plot: PlotId) -> Candidates<'a, '_> {
        Candidates {
            units: self.units,
            ranks: self.index().map(|index| ranks_at(index, plot)),
        }
    }

    pub(in crate::tactics) fn nearby<'b>(
        &self,
        plot: PlotId,
        neighbors: &[PlotId],
        ranks: &'b mut Vec<PlotRank>,
    ) -> Candidates<'a, 'b> {
        Candidates {
            units: self.units,
            ranks: self.index().map(|index| {
                ranks.clear();
                ranks.extend_from_slice(ranks_at(index, plot));
                for &neighbor in neighbors {
                    ranks.extend_from_slice(ranks_at(index, neighbor));
                }
                ranks.sort_unstable_by_key(|&(_, rank)| rank);
                ranks.dedup_by_key(|&mut (_, rank)| rank);
                ranks.as_slice()
            }),
        }
    }
}

fn ranks_at(index: &[PlotRank], plot: PlotId) -> &[PlotRank] {
    let start = index.partition_point(|&(p, _)| p < plot);
    let tail = &index[start..];
    let count = tail.iter().take_while(|&&(p, _)| p == plot).count();
    &tail[..count]
}
