use super::*;

#[derive(Clone, Copy)]
struct Candidate {
    plot: PlotId,
    history: Option<SiteHistory>,
    priority: u32,
}

pub(super) fn materialize(rules: &Ruleset, game: &mut Game, kind: SiteKind) {
    // Eliminated civilizations retain their roster entries.
    let majors = game
        .players
        .iter()
        .filter(|(_, player)| player.kind == PlayerKind::Major)
        .count();
    let target = majors
        * match kind {
            SiteKind::Antiquity => 6,
            SiteKind::Shipwreck => 2,
        };
    let selected = select(rules, game, kind, target);
    let mut used = BTreeMap::new();
    for history in selected.iter().filter_map(|candidate| candidate.history) {
        match history.source {
            SiteHistorySource::Battle { participants, .. } => {
                for participant in participants {
                    *used.entry(participant).or_default() += 1;
                }
            }
            SiteHistorySource::TribalVillage { collector }
            | SiteHistorySource::BarbarianOutpost { clearer: collector } => {
                *used.entry(collector).or_default() += 1;
            }
        }
    }

    let mut origins: Vec<_> = game
        .players
        .iter()
        .filter(|(_, player)| matches!(player.kind, PlayerKind::Major | PlayerKind::CityState))
        .map(|(id, player)| {
            let start = game
                .systems
                .culture
                .people_effects
                .starting_plots
                .get(&id)
                .copied()
                .or_else(|| {
                    player
                        .capital_identity
                        .map(|capital| capital.first_founded_plot)
                })
                .filter(|&plot| game.board.get(plot).is_some());
            (id, player.era, start)
        })
        .collect();
    // Authored and old states can lack all assigned starts. In that case every
    // roster entry has the same distance, and usage and player order still apply.
    if origins.iter().any(|&(_, _, start)| start.is_some()) {
        origins.retain(|&(_, _, start)| start.is_some());
    }

    for Candidate { plot, history, .. } in selected {
        let site = match history {
            Some(history) => history.stock_site(),
            None => {
                let mut by_priority = origins
                    .iter()
                    .map(|&(id, era, start)| {
                        let distance = start
                            .and_then(|start| game.board.distance(start, plot))
                            .unwrap_or(0);
                        let priority =
                            u64::from(distance) + 2 * used.get(&id).copied().unwrap_or(0);
                        (priority, id, era)
                    })
                    .collect::<Vec<_>>();
                by_priority.sort_unstable_by_key(|&(priority, id, _)| (priority, id));
                let Some(&(_, _, personal_era)) = by_priority.first() else {
                    continue;
                };
                let era = fallback_era(&mut game.rng.gameplay, personal_era);
                let civilizations: Vec<_> =
                    by_priority.iter().take(2).map(|&(_, id, _)| id).collect();
                for &id in &civilizations {
                    *used.entry(id).or_default() += 1;
                }
                let provenance = if let [actor, target] = civilizations.as_slice() {
                    Some(ArtifactProvenance {
                        artifact_type: match kind {
                            SiteKind::Antiquity => ArtifactType::LandBattle,
                            SiteKind::Shipwreck => ArtifactType::NavalBattle,
                        },
                        actor: ArtifactOrigin {
                            civilization: *actor,
                            era,
                        },
                        target: Some(ArtifactOrigin {
                            civilization: *target,
                            era,
                        }),
                    })
                } else {
                    None
                };
                Site {
                    kind,
                    era,
                    civilizations,
                    provenance,
                }
            }
        };
        game.systems.culture.sites.insert(plot, site);
    }
}

fn fallback_era(rng: &mut crate::rng::Rng, personal_era: Era) -> Era {
    const ERAS: [Era; 9] = [
        Era::Ancient,
        Era::Classical,
        Era::Medieval,
        Era::Renaissance,
        Era::Industrial,
        Era::Modern,
        Era::Atomic,
        Era::Information,
        Era::Future,
    ];
    let count = personal_era as u16 + 1;
    let mut draw = rng.native_below(count * (count + 3) / 2);
    for (index, &era) in ERAS[..usize::from(count)].iter().enumerate() {
        let weight = u32::from(count) + 1 - index as u32;
        if draw < weight {
            return era.min(Era::Industrial);
        }
        draw -= weight;
    }
    unreachable!("era draw is bounded by the total weight")
}

fn select(rules: &Ruleset, game: &Game, kind: SiteKind, target: usize) -> Vec<Candidate> {
    let state = &game.systems.culture;
    let occupied: BTreeSet<_> = game
        .units
        .iter()
        .filter(|&(id, unit)| {
            unit.hp > 0
                && rules
                    .units
                    .get(unit.kind.as_str())
                    .is_some_and(|definition| {
                        definition.class != UnitClass::Religious
                            && !definition.can_trade
                            && unit.kind != "spy"
                            && !crate::air::deployed(game, id)
                    })
        })
        .map(|(_, unit)| unit.plot)
        .collect();
    let mut candidates = BTreeMap::new();

    // Older snapshots retain one record per plot. Process those records before any
    // moments recorded after loading the snapshot.
    let history = state
        .site_history
        .iter()
        .map(|(&plot, &history)| (plot, history))
        .chain(state.stock_site_history.iter().copied())
        .filter(|(_, history)| history.source.kind() == kind);
    for (plot, history) in history {
        if let Some(priority) = available_priority(game, kind, &occupied, &candidates, plot) {
            candidates.insert(plot, candidate(plot, Some(history), priority * 100));
            continue;
        }
        let Some(hex) = game.board.hex(plot) else {
            continue;
        };
        let geometry = game.board.geometry();
        for direction in [5, 0, 1, 2, 3, 4] {
            let Some(neighbor) = geometry.id_at(hex.neighbor(direction)) else {
                continue;
            };
            if neighbor != plot
                && let Some(priority) =
                    available_priority(game, kind, &occupied, &candidates, neighbor)
            {
                candidates.insert(neighbor, candidate(neighbor, Some(history), priority * 50));
            }
        }
    }

    if candidates.len() < target {
        for plot in game.board.ids() {
            if let Some(priority) = available_priority(game, kind, &occupied, &candidates, plot) {
                candidates.insert(plot, candidate(plot, None, priority));
            }
        }
    }

    let mut ranked: Vec<_> = candidates.into_values().collect();
    sort_by_priority(&mut ranked);
    ranked.truncate(target);
    ranked
}

fn candidate(plot: PlotId, history: Option<SiteHistory>, priority: u32) -> Candidate {
    Candidate {
        plot,
        history,
        priority,
    }
}

fn available_priority(
    game: &Game,
    kind: SiteKind,
    occupied: &BTreeSet<PlotId>,
    candidates: &BTreeMap<PlotId, Candidate>,
    plot: PlotId,
) -> Option<u32> {
    let tile = game.board.get(plot)?;
    let state = &game.systems.culture;
    if site_kind_for_plot(tile) != Some(kind)
        || tile.feature == Some(Feature::Ice)
        || (kind == SiteKind::Shipwreck && crate::geography::is_lake(game, plot))
        || tile.resource.is_some()
        || tile.city.is_some()
        || tile.district.is_some()
        || tile.improvement.is_some()
        || tile.wonder.is_some()
        || crate::geography::natural_wonder_at(game, plot).is_some()
        || state.sites.contains_key(&plot)
        || state.exhausted_sites.contains(&plot)
        || game.world.camps.contains_key(&plot)
        || game.systems.npc.villages.contains(&plot)
        || game
            .systems
            .environment
            .hazards
            .get(&plot)
            .is_some_and(|hazard| hazard.submerged)
        || candidates.contains_key(&plot)
        || game
            .board
            .neighbors_into(plot, &mut [plot; 6])
            .iter()
            .any(|neighbor| candidates.contains_key(neighbor))
    {
        return None;
    }

    let terrain = match tile.terrain {
        Terrain::Desert => 5,
        Terrain::Tundra => 3,
        Terrain::Grassland | Terrain::Plains | Terrain::Coast => 2,
        Terrain::Snow => 1,
        Terrain::Ocean | Terrain::Mountain => 0,
    };
    let feature = match tile.feature {
        Some(Feature::Rainforest) => 5,
        Some(Feature::Woods | Feature::Oasis | Feature::Marsh) => 2,
        Some(Feature::Floodplains | Feature::Geothermal) => 1,
        _ if game
            .systems
            .environment
            .hazards
            .get(&plot)
            .is_some_and(|hazard| hazard.volcanic_soil) =>
        {
            1
        }
        _ => 0,
    };
    let owner = match tile.owner {
        None => 3,
        Some(owner)
            if game
                .players
                .get(owner)
                .is_some_and(|p| p.kind == PlayerKind::Major) =>
        {
            2
        }
        Some(_) => 1,
    };
    let route = if tile.road.exists() { 1 } else { 2 };
    let unit = if occupied.contains(&plot) { 1 } else { 2 };
    Some((terrain + feature + plot.0 % 10) * route * owner * unit)
}

const INSERTION_CUTOFF: usize = 28;

/// Priority is the sole key. Partition swaps decide the order of equal candidates,
/// so changing the sort can move sites even when all plot facts stay the same.
fn sort_by_priority(candidates: &mut [Candidate]) {
    if let Some(log_len) = candidates.len().checked_ilog2() {
        partition_by_priority(candidates, 2 * log_len);
    }
    for index in 1..candidates.len() {
        let candidate = candidates[index];
        let mut slot = index;
        while slot > 0 && candidates[slot - 1].priority < candidate.priority {
            candidates[slot] = candidates[slot - 1];
            slot -= 1;
        }
        candidates[slot] = candidate;
    }
}

fn partition_by_priority(mut candidates: &mut [Candidate], mut depth: u32) {
    while candidates.len() > INSERTION_CUTOFF {
        if depth == 0 {
            heap_sort(candidates);
            return;
        }
        depth -= 1;
        let mut pivots = [
            candidates[0].priority,
            candidates[candidates.len() / 2].priority,
            candidates[candidates.len() - 1].priority,
        ];
        pivots.sort_unstable();
        let pivot = pivots[1];
        let mut left = 0;
        let mut right = candidates.len() - 1;
        loop {
            while candidates[left].priority > pivot {
                left += 1;
            }
            while candidates[right].priority < pivot {
                right -= 1;
            }
            if left >= right {
                break;
            }
            candidates.swap(left, right);
            left += 1;
            right -= 1;
        }
        let (left, right) = candidates.split_at_mut(left);
        partition_by_priority(right, depth);
        candidates = left;
    }
}

fn heap_sort(candidates: &mut [Candidate]) {
    for root in (0..candidates.len() / 2).rev() {
        sift_down(candidates, root);
    }
    for end in (1..candidates.len()).rev() {
        candidates.swap(0, end);
        sift_down(&mut candidates[..end], 0);
    }
}

fn sift_down(candidates: &mut [Candidate], mut root: usize) {
    while root < candidates.len() / 2 {
        let left = 2 * root + 1;
        let right = left + 1;
        let child = if right < candidates.len()
            && candidates[right].priority <= candidates[left].priority
        {
            right
        } else {
            left
        };
        if candidates[root].priority <= candidates[child].priority {
            return;
        }
        candidates.swap(root, child);
        root = child;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked(count: u32, priority: impl Fn(u32) -> u32) -> Vec<u32> {
        let mut candidates: Vec<_> = (0..count)
            .map(|plot| candidate(PlotId(plot), None, priority(plot)))
            .collect();
        sort_by_priority(&mut candidates);
        candidates
            .into_iter()
            .map(|candidate| candidate.plot.0)
            .collect()
    }

    #[test]
    fn sparse_history_scans_later_fallback_plots_and_allows_them_to_rank_higher() {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, crate::setup::GameConfig::default()).unwrap();
        game.board = crate::hex::Board::new(
            20,
            1,
            false,
            Plot {
                terrain: Terrain::Mountain,
                ..Default::default()
            },
        );
        game.systems.geography = Default::default();
        game.systems.environment.hazards.clear();
        game.systems.npc.villages.clear();
        game.world.camps.clear();
        game.units = Default::default();

        let owner = game.players.insert(Player {
            kind: PlayerKind::CityState,
            alive: true,
            ..Default::default()
        });
        let poor_history = PlotId(0);
        *game.board.get_mut(poor_history).unwrap() = Plot {
            terrain: Terrain::Snow,
            owner: Some(owner),
            road: crate::RouteTier::Ancient,
            route_pillaged: true,
            ..Default::default()
        };
        game.units.insert(Unit {
            kind: "builder".into(),
            plot: poor_history,
            owner,
            hp: 100,
            ..Default::default()
        });
        game.systems.culture.stock_site_history.push((
            poor_history,
            SiteHistory {
                era: Era::Ancient,
                source: SiteHistorySource::BarbarianOutpost {
                    clearer: PlayerId(0),
                },
                actor_era: Some(Era::Ancient),
                target_era: None,
            },
        ));
        for id in [2, 8, 17] {
            *game.board.get_mut(PlotId(id)).unwrap() = Plot {
                terrain: Terrain::Desert,
                feature: Some(Feature::Rainforest),
                ..Default::default()
            };
        }

        let selected = select(&rules, &game, SiteKind::Antiquity, 2);
        assert_eq!(
            selected
                .iter()
                .map(|candidate| (candidate.plot, candidate.priority))
                .collect::<Vec<_>>(),
            [(PlotId(8), 216), (PlotId(17), 204)]
        );
        assert!(selected.iter().all(|candidate| candidate.history.is_none()));
        assert_eq!(
            select(&rules, &game, SiteKind::Antiquity, 1)[0].priority,
            100
        );
    }

    #[test]
    fn priority_sort_cutoff_and_ties_match_observed_order() {
        assert_eq!(ranked(28, |_| 1), (0..28).collect::<Vec<_>>());
        assert_eq!(ranked(29, |_| 1), (0..29).rev().collect::<Vec<_>>());
        assert_eq!(ranked(56, |_| 1), (0..56).rev().collect::<Vec<_>>());
        assert_eq!(
            ranked(57, |_| 1),
            (29..57).rev().chain(0..29).collect::<Vec<_>>()
        );
        assert_eq!(ranked(58, |_| 1), (29..58).chain(0..29).collect::<Vec<_>>());
        assert_eq!(
            ranked(38, |id| id % 5),
            [
                34, 4, 29, 9, 24, 14, 19, 33, 3, 28, 8, 23, 13, 18, 37, 32, 27, 22, 17, 12, 7, 2,
                16, 21, 11, 26, 6, 31, 1, 36, 20, 15, 25, 10, 30, 5, 35, 0,
            ]
        );
    }
}
