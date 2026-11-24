//! Ordered plot additions by actual unit sight sources.
use super::*;

pub(super) struct UnitSightEvents {
    previous: BTreeMap<PlayerId, Shared<BTreeSet<PlotId>>>,
    incoming: BTreeMap<PlayerId, Vec<PlayerId>>,
    outgoing: BTreeMap<PlayerId, Vec<PlayerId>>,
    stationary: Option<Vec<Option<SightPlots>>>,
    moved: BTreeMap<PlayerId, PublishedSight>,
}

impl UnitSightEvents {
    pub(super) fn new(
        game: &Game,
        observers: &[PlayerSight],
        stationary: Option<Vec<Option<SightPlots>>>,
        moved: BTreeMap<PlayerId, PublishedSight>,
    ) -> Self {
        let mut previous = BTreeMap::new();
        let mut incoming = BTreeMap::<_, Vec<_>>::new();
        let mut outgoing = BTreeMap::<_, Vec<_>>::new();
        for sight in observers {
            previous.insert(
                sight.actor,
                game.players.get(sight.actor).unwrap().visible.clone(),
            );
            for partner in sight.partners() {
                outgoing.entry(partner).or_default().push(sight.actor);
                incoming.entry(sight.actor).or_default().push(partner);
            }
        }
        Self {
            previous,
            incoming,
            outgoing,
            stationary,
            moved,
        }
    }

    pub(super) fn transitions_for(
        &self,
        owner: PlayerId,
        waypoints: &[PublishedSight],
        final_sight: Option<&PublishedSight>,
        suzerain: &BTreeMap<PlayerId, BTreeSet<PlotId>>,
        check_shared_recipients: bool,
    ) -> Vec<UnitSightAddition> {
        let stationary = |recipient, plot| {
            self.previous[&recipient].contains(&plot)
                && (self.stationary.as_ref().is_some_and(|sight| {
                    let partners = self.incoming.get(&recipient).into_iter().flatten().copied();
                    std::iter::once(recipient).chain(partners).any(|id| {
                        matches!(sight.get(id.index()), Some(Some(base)) if base.contains(plot))
                    })
                }) || suzerain
                    .get(&recipient)
                    .is_some_and(|shared| shared.contains(&plot)))
        };
        let recipients = std::iter::once(owner).chain(
            self.outgoing
                .get(&owner)
                .into_iter()
                .flatten()
                .copied()
                .filter(|_| check_shared_recipients),
        );
        let moved = self.moved.get(&owner);
        let mut transitions = unit_sight_transitions(
            waypoints.iter().chain(moved),
            |plot| {
                recipients
                    .clone()
                    .all(|recipient| self.previous[&recipient].contains(&plot))
            },
            |plot| {
                recipients
                    .clone()
                    .all(|recipient| stationary(recipient, plot))
            },
        );
        // A full sight refresh can also see a new unit or a changed sight range.
        // Only a recorded source addition can trigger through a shared recipient.
        transitions.extend(unit_sight_transitions(
            final_sight.into_iter(),
            |plot| {
                moved.is_some_and(|source| source.plots.contains(&plot))
                    || waypoints.last().map_or_else(
                        || self.previous[&owner].contains(&plot),
                        |previous| previous.plots.contains(&plot) || stationary(owner, plot),
                    )
            },
            |_| false,
        ));
        transitions
    }
}

pub(super) fn collect_moved_unit_sight(
    rules: &crate::rules::Ruleset,
    game: &Game,
    moved_units: impl Iterator<Item = UnitId>,
    ground_sight: Option<&GroundSight>,
    carrier_ranges: &BTreeMap<UnitId, u32>,
    interests: &SightInterests,
) -> BTreeMap<PlayerId, PublishedSight> {
    let mut seen = BTreeSet::new();
    let mut owners = BTreeMap::<_, SightPlots>::new();
    for id in moved_units.filter(|&id| seen.insert(id)) {
        let Some(unit) = game.units.get(id) else {
            continue;
        };
        let relevant_owner = game.players.get(unit.owner).is_some_and(|player| {
            player.kind == PlayerKind::Barbarian
                || player.kind == PlayerKind::Major && interests.has_discoveries()
        });
        if !relevant_owner {
            continue;
        }
        let Some((source, definition)) = SightSource::from_unit(rules, game, id, unit) else {
            continue;
        };
        let range = crate::query::unit_sight_range_with_carriers(
            rules,
            game,
            id,
            unit,
            definition,
            Some(carrier_ranges),
        )
        .unwrap_or(2);
        owners
            .entry(unit.owner)
            .or_insert_with(|| SightPlots::new(game.board.plots.len()))
            .reveal_unit(
                ground_sight,
                rules,
                game,
                id,
                (source, range),
                Some(interests),
            );
    }
    owners
        .into_iter()
        .map(|(id, sight)| (id, sight.publish()))
        .collect()
}

fn unit_sight_transitions<'a>(
    sources: impl Iterator<Item = &'a PublishedSight>,
    previous: impl Fn(PlotId) -> bool,
    stationary: impl Fn(PlotId) -> bool,
) -> Vec<UnitSightAddition> {
    let mut additions = Vec::new();
    let mut last_waypoint: Option<&PublishedSight> = None;
    for sight in sources {
        for addition in &sight.additions {
            let plot = addition.plot;
            let already_visible = last_waypoint.map_or_else(
                || previous(plot),
                |last| last.plots.contains(&plot) || stationary(plot),
            );
            if !already_visible {
                additions.push(*addition);
            }
        }
        last_waypoint = Some(sight);
    }
    additions
}
