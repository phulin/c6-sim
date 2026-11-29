use super::{
    Boost, Condition, Historical, Metric, catalog, eligible_with_sources, evaluate, grant_eligible,
};
use crate::research::{
    ResearchKey,
    membership::{CivicId, TechnologyId},
};
use crate::{
    engine::{GameEvent, Production},
    ids::{CityId, PlayerId, PlotId, ReligionId},
    model::{BuildingKind, DistrictKind, Era, Game, PlayerKind, UnitKind},
    rules::Ruleset,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Bound::{Excluded, Unbounded},
    sync::{Arc, OnceLock},
};

/// Inputs that can make an automatic condition newly true.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    Historical(Historical),
    Killer(UnitKind),
    Victim(UnitKind),
    WonderEra(Era),
    Research(ResearchKey),
    Units,
    Building(BuildingKind),
    Districts,
    Improvements,
    Population,
    MetMajor,
    MetCityState,
    TradeRoutes,
    ForeignTradeRoutes,
    ReligionCities,
    Pantheon,
    Religion,
    Alliance,
    Government,
    Policies,
    // Recruited people remain in the roster after retirement.
    // Every registered grant emits GreatPersonRecruited.
    GreatPeople,
    GreatPersonClass(crate::culture::Class),
    Parks,
    ThemedBuilding,
    DistrictAppeal(DistrictKind),
    // Geography records this once, after actual construction on a foreign continent.
    ForeignAirfield,
}

impl Source {
    /// Every write that can change these inputs is accounted for while tracking.
    fn is_exact(self) -> bool {
        matches!(
            self,
            Self::Historical(_)
                | Self::Killer(_)
                | Self::Victim(_)
                | Self::Research(_)
                | Self::Building(_)
                | Self::MetMajor
                | Self::MetCityState
                | Self::TradeRoutes
                | Self::ReligionCities
                | Self::Pantheon
                | Self::Religion
                | Self::Alliance
                | Self::Government
                | Self::GreatPeople
                | Self::Parks
                | Self::ForeignAirfield
        )
    }
}

fn dependencies(condition: &Condition, add: &mut impl FnMut(Source)) -> bool {
    use Metric as M;
    use Source as S;
    match condition {
        Condition::AtLeast(M::Buildings(kind), _) => {
            add(S::Building(*kind));
        }
        Condition::AtLeast(M::PowerPlants, _) => {
            for kind in evaluate::POWER_PLANT_KINDS {
                add(S::Building(kind));
            }
        }
        Condition::AtLeast(metric, _) => add(match metric {
            M::Historical(h) => S::Historical(*h),
            M::Kills(key) => S::Killer((*key).into()),
            M::Victims(key) => S::Victim((*key).into()),
            M::Units(_) | M::ClassUnits(_) | M::LandCombatUnits | M::Corps | M::Armies => S::Units,
            M::Buildings(_) | M::PowerPlants => unreachable!("handled by building arm"),
            M::Districts(_) | M::CompletedDistricts(_) | M::SpecialtyKinds | M::DistrictsTotal => {
                S::Districts
            }
            M::Improvements(_)
            | M::ImprovementsTotal
            | M::UnpillagedImprovements(_)
            | M::ImprovementResources(_)
            | M::ImprovementOnResource(_, _)
            | M::ResourceImproved(_) => S::Improvements,
            M::CityPopulation | M::MaximumPopulation => S::Population,
            M::MetMajors => S::MetMajor,
            M::MetCityStates => S::MetCityState,
            M::TradeRoutes => S::TradeRoutes,
            M::ForeignTradeRoutes => S::ForeignTradeRoutes,
            M::ReligionCities => S::ReligionCities,
            M::GreatPeople => S::GreatPeople,
            M::GreatPeopleClass(class) => S::GreatPersonClass(*class),
            M::Artifacts | M::Works => S::ThemedBuilding,
            M::Parks => S::Parks,
            M::GovernmentSlots | M::GovernmentTier => S::Government,
            M::Policies => S::Policies,
        }),
        Condition::Technology(key) => add(S::Research((*key).into())),
        Condition::Civic(key) => add(S::Research((*key).into())),
        Condition::Pantheon => add(S::Pantheon),
        Condition::Religion => add(S::Religion),
        Condition::Alliance => add(S::Alliance),
        Condition::WorldWonder => return false,
        Condition::WonderEraAtLeast(minimum) => {
            for era in [
                Era::Ancient,
                Era::Classical,
                Era::Medieval,
                Era::Renaissance,
                Era::Industrial,
                Era::Modern,
                Era::Atomic,
                Era::Information,
            ] {
                if era >= *minimum {
                    add(S::WonderEra(era));
                }
            }
        }
        Condition::CompletedSpecialtyDistrict => add(S::Districts),
        Condition::UniversityByMountain => {
            // Map setup establishes mountain adjacency. During play it can
            // only decrease, and building notifications read the live terrain.
            add(S::Building(BuildingKind::University));
        }
        Condition::BreathtakingNeighborhood => {
            add(S::Districts);
            add(S::DistrictAppeal(DistrictKind::Neighborhood));
        }
        Condition::ForeignContinentAirfield => add(S::ForeignAirfield),
        Condition::ThemedBuilding => add(S::ThemedBuilding),
        Condition::All(children) => {
            let mut complete = !children.is_empty();
            for child in children {
                complete &= dependencies(child, add);
            }
            return complete;
        }
        Condition::ResourceImprovementEvent { .. }
        | Condition::ExternalOnly(_)
        | Condition::Unavailable(_) => return false,
    }
    true
}

const TRIGGER_BATCHES: usize =
    (TechnologyId::ALL.len() + CivicId::ALL.len()).div_ceil(u128::BITS as usize);

/// Bits follow the installed publication catalog's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TriggerSet([u128; TRIGGER_BATCHES]);

impl TriggerSet {
    fn insert(&mut self, index: usize) {
        self.0[index / u128::BITS as usize] |= 1 << (index % u128::BITS as usize);
    }

    fn union(&mut self, other: Self) {
        for (batch, additional) in self.0.iter_mut().zip(other.0) {
            *batch |= additional;
        }
    }

    #[cfg(test)]
    fn contains(self, index: usize) -> bool {
        let bits = u128::BITS as usize;
        self.0[index / bits] & (1 << (index % bits)) != 0
    }

    fn without(self, other: Self) -> Self {
        Self(std::array::from_fn(|index| self.0[index] & !other.0[index]))
    }

    fn is_empty(self) -> bool {
        self.0.into_iter().all(|batch| batch == 0)
    }

    fn indices(self) -> impl Iterator<Item = usize> {
        self.0
            .into_iter()
            .enumerate()
            .flat_map(|(batch, mut remaining)| {
                std::iter::from_fn(move || {
                    if remaining == 0 {
                        return None;
                    }
                    let bit = remaining.trailing_zeros() as usize;
                    remaining &= remaining - 1;
                    Some(batch * u128::BITS as usize + bit)
                })
            })
    }
}

#[derive(Debug)]
struct Listeners {
    entries: Vec<catalog::Automatic>,
    by_source: BTreeMap<Source, TriggerSet>,
    standing: TriggerSet,
    building_families: evaluate::BuildingFamilies,
}

impl Listeners {
    fn new(rules: &Ruleset) -> Self {
        let entries: Vec<_> = catalog::publication(rules).collect();
        let mut by_source = BTreeMap::<_, TriggerSet>::new();
        let mut standing = TriggerSet::default();
        for (index, entry) in entries.iter().enumerate() {
            let mut exact = true;
            let complete = dependencies(entry.condition, &mut |source| {
                exact &= source.is_exact();
                by_source.entry(source).or_default().insert(index);
            });
            if !complete || !exact {
                standing.insert(index);
            }
        }

        // Compile replacement identities into the notification lookup. The
        // condition still uses the same replacement semantics as the oracle.
        let canonical = by_source.clone();
        let building_families = evaluate::BuildingFamilies::new(rules);
        let aliases = UnitKind::ALL
            .iter()
            .copied()
            .flat_map(|unit| {
                let base = evaluate::base(rules, unit);
                [
                    (Source::Killer(unit), Source::Killer(base)),
                    (Source::Victim(unit), Source::Victim(base)),
                ]
            })
            .chain(
                building_families
                    .aliases()
                    .map(|(actual, root)| (Source::Building(actual), Source::Building(root))),
            )
            .chain(DistrictKind::ALL.iter().copied().map(|kind| {
                let base =
                    crate::civilization::infrastructure::district_root(rules, kind).unwrap_or(kind);
                (Source::DistrictAppeal(kind), Source::DistrictAppeal(base))
            }));
        for (actual, base) in aliases {
            if let Some(&triggers) = canonical.get(&base) {
                by_source.insert(actual, triggers);
            } else {
                by_source.remove(&actual);
            }
        }

        Self {
            entries,
            by_source,
            standing,
            building_families,
        }
    }
}

/// Derived data maintained only while an exclusive runner owns all mutations.
#[derive(Debug, Default)]
pub(crate) struct TrackedInputs {
    listeners: Option<Arc<Listeners>>,
    needs_standing_pass: bool,
    dirty: BTreeMap<PlayerId, TriggerSet>,
    improvements: OnceLock<ImprovementIndex>,
    counts: StandingCounts,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ImprovementIndex {
    owners: BTreeMap<PlotId, PlayerId>,
    plots: BTreeMap<PlayerId, BTreeSet<PlotId>>,
}

impl ImprovementIndex {
    pub(super) fn new(game: &Game) -> Self {
        let mut index = Self::default();
        for (offset, tile) in game.board.plots.iter().enumerate() {
            if let Some(owner) = tile.owner.filter(|_| tile.improvement.is_some()) {
                index.insert(PlotId(offset as u32), owner);
            }
        }
        index
    }

    pub(super) fn plots(&self, actor: PlayerId) -> impl Iterator<Item = PlotId> + '_ {
        self.plots.get(&actor).into_iter().flatten().copied()
    }

    fn insert(&mut self, plot: PlotId, owner: PlayerId) {
        self.owners.insert(plot, owner);
        self.plots.entry(owner).or_default().insert(plot);
    }

    fn update(&mut self, plot: PlotId, owner: Option<PlayerId>) {
        let old = self.owners.get(&plot).copied();
        if old == owner {
            return;
        }
        if let Some(old) = old {
            self.owners.remove(&plot);
            let plots = self.plots.get_mut(&old).expect("indexed plot owner");
            plots.remove(&plot);
            if plots.is_empty() {
                self.plots.remove(&old);
            }
        }
        if let Some(owner) = owner {
            self.insert(plot, owner);
        }
    }
}

/// Counts of live records touched only by the corresponding membership writes.
#[derive(Clone, Debug, Default)]
pub(super) struct StandingCounts {
    routes: BTreeMap<PlayerId, u32>,
    alliances: BTreeMap<PlayerId, u32>,
    parks: BTreeMap<PlayerId, u32>,
    parks_by_city: BTreeMap<CityId, u32>,
}

impl StandingCounts {
    fn new(game: &Game) -> Self {
        let mut counts = Self::default();
        for (_, route) in game.trade_routes.iter() {
            *counts.routes.entry(route.owner).or_default() += 1;
        }
        for (&key, relation) in &game.diplomacy.relations {
            let a = PlayerId((key >> 32) as u32);
            let b = PlayerId(key as u32);
            if relation.alliance && a < b && game.players.contains(a) && game.players.contains(b) {
                *counts.alliances.entry(a).or_default() += 1;
                *counts.alliances.entry(b).or_default() += 1;
            }
        }
        for park in &game.systems.culture.parks {
            *counts.parks_by_city.entry(park.city).or_default() += 1;
            if let Some(city) = game.cities.get(park.city) {
                *counts.parks.entry(city.owner).or_default() += 1;
            }
        }
        counts
    }

    pub(super) fn routes(&self, actor: PlayerId) -> u32 {
        self.routes.get(&actor).copied().unwrap_or(0)
    }

    pub(super) fn parks(&self, actor: PlayerId) -> u32 {
        self.parks.get(&actor).copied().unwrap_or(0)
    }

    pub(super) fn allied(&self, actor: PlayerId) -> bool {
        self.alliances.contains_key(&actor)
    }
}

fn adjust<K: Ord>(counts: &mut BTreeMap<K, u32>, key: K, count: u32, added: bool) {
    if added {
        *counts.entry(key).or_default() += count;
    } else if let std::collections::btree_map::Entry::Occupied(mut entry) = counts.entry(key) {
        *entry.get_mut() -= count;
        if *entry.get() == 0 {
            entry.remove();
        }
    }
}

fn counts_mut(game: &mut Game) -> Option<&mut StandingCounts> {
    let tracking = game.systems.research_boosts.tracking.as_mut()?;
    tracking.listeners.as_ref()?;
    Some(&mut tracking.counts)
}

pub(super) fn standing_counts(game: &Game) -> Option<&StandingCounts> {
    let tracking = game.systems.research_boosts.tracking.as_ref()?;
    tracking.listeners.as_ref()?;
    Some(&tracking.counts)
}

pub(crate) fn contact_added(game: &mut Game, actor: PlayerId, other: PlayerId) {
    let source = match game.players.get(other).map(|player| player.kind) {
        Some(PlayerKind::Major) => Source::MetMajor,
        Some(PlayerKind::CityState) => Source::MetCityState,
        _ => return,
    };
    mark(game, actor, source);
}

/// A city can cross the Inspiration's follower threshold with the same
/// recorded Religion, which can already hold the city at a tie.
pub(crate) fn religion_city_followers_changed(
    game: &mut Game,
    city: CityId,
    previous_population: u32,
    previous_followers: &BTreeMap<ReligionId, u32>,
) {
    let Some(listeners) = game
        .systems
        .research_boosts
        .tracking
        .as_ref()
        .and_then(|tracking| tracking.listeners.as_ref())
    else {
        return;
    };
    if !listeners.by_source.contains_key(&Source::ReligionCities) {
        return;
    }
    let state = game.cities.get(city).unwrap();
    let mut players = Vec::new();
    for (&religion, &followers) in &state.religion_followers {
        let previous = previous_followers.get(&religion).copied().unwrap_or(0);
        if evaluate::strict_city_followers(followers, state.population)
            && !evaluate::strict_city_followers(previous, previous_population)
        {
            players.extend(game.players.iter().filter_map(|(actor, player)| {
                (player.religion == Some(religion)).then_some(actor)
            }));
        }
    }
    for actor in players {
        mark(game, actor, Source::ReligionCities);
    }
}

pub(crate) fn route_changed(game: &mut Game, actor: PlayerId, added: bool) {
    if let Some(counts) = counts_mut(game) {
        adjust(&mut counts.routes, actor, 1, added);
        mark(game, actor, Source::TradeRoutes);
    }
}

/// The relationship's alliance flag changed for both participants.
pub(crate) fn alliance_changed(game: &mut Game, a: PlayerId, b: PlayerId, allied: bool) {
    if a == b || !game.players.contains(a) || !game.players.contains(b) {
        return;
    }
    if let Some(counts) = counts_mut(game) {
        adjust(&mut counts.alliances, a, 1, allied);
        adjust(&mut counts.alliances, b, 1, allied);
        mark(game, a, Source::Alliance);
        mark(game, b, Source::Alliance);
    }
}

pub(crate) fn park_changed(game: &mut Game, city: CityId, added: bool) {
    let owner = game.cities.get(city).map(|city| city.owner);
    if let Some(counts) = counts_mut(game) {
        adjust(&mut counts.parks_by_city, city, 1, added);
        if let Some(owner) = owner {
            adjust(&mut counts.parks, owner, 1, added);
            mark(game, owner, Source::Parks);
        }
    }
}

pub(crate) fn park_city_owner_changed(
    game: &mut Game,
    city: CityId,
    previous: Option<PlayerId>,
    current: Option<PlayerId>,
) {
    if previous == current {
        return;
    }
    let Some(counts) = counts_mut(game) else {
        return;
    };
    let Some(count) = counts.parks_by_city.get(&city).copied() else {
        return;
    };
    if let Some(previous) = previous {
        adjust(&mut counts.parks, previous, count, false);
    }
    if let Some(current) = current {
        adjust(&mut counts.parks, current, count, true);
    }
    for owner in [previous, current].into_iter().flatten() {
        mark(game, owner, Source::Parks);
    }
}

pub(crate) fn track(game: &mut Game) {
    game.stop_operating_building_tracking();
    game.systems.research_boosts.tracking = Some(TrackedInputs::default());
}

pub(crate) fn untrack(game: &mut Game) {
    game.stop_operating_building_tracking();
    game.systems.research_boosts.tracking = None;
}

pub(crate) fn reconcile_buildings(game: &mut Game) {
    if game.systems.research_boosts.tracking.is_some() {
        for (owner, kind) in crate::model::bookkeeping::OperatingBuildingDistricts::refresh(game) {
            mark(game, owner, Source::Building(kind));
        }
    }
}

pub(super) fn building_families(game: &Game) -> Option<&evaluate::BuildingFamilies> {
    let listeners = game
        .systems
        .research_boosts
        .tracking
        .as_ref()?
        .listeners
        .as_ref()?;
    Some(&listeners.building_families)
}

pub(crate) fn require_standing_pass(game: &mut Game) {
    if let Some(tracking) = &mut game.systems.research_boosts.tracking {
        tracking.needs_standing_pass = true;
    }
}

pub(crate) fn needs_standing_pass(game: &Game) -> bool {
    game.systems
        .research_boosts
        .tracking
        .as_ref()
        .is_none_or(|tracking| tracking.listeners.is_none() || tracking.needs_standing_pass)
}

/// Returns true when this pass has to establish its baseline against all rows.
pub(crate) fn begin_standing_pass(rules: &Ruleset, game: &mut Game) -> bool {
    let Some(tracking) = &mut game.systems.research_boosts.tracking else {
        return true;
    };
    // A conservative pass can follow mutations outside the scoped plot hooks.
    tracking.improvements.take();
    tracking.needs_standing_pass = false;
    if tracking.listeners.is_some() {
        return false;
    }
    if game.operating_building_districts().is_none() {
        reconcile_buildings(game);
    }
    let counts = StandingCounts::new(game);
    let tracking = game.systems.research_boosts.tracking.as_mut().unwrap();
    tracking.counts = counts;
    tracking.listeners = Some(Arc::new(Listeners::new(rules)));
    true
}

pub(crate) fn mark(game: &mut Game, actor: PlayerId, source: Source) {
    let Some(tracking) = &mut game.systems.research_boosts.tracking else {
        return;
    };
    let Some(listeners) = &tracking.listeners else {
        return;
    };
    let Some(&subscribed) = listeners.by_source.get(&source) else {
        return;
    };
    // A scheduled snapshot pass already visits the standing subset. Exact
    // inputs stay pending so they can enter that pass in catalog order.
    let pending = if tracking.needs_standing_pass {
        subscribed.without(listeners.standing)
    } else {
        subscribed
    };
    if !pending.is_empty() {
        tracking.dirty.entry(actor).or_default().union(pending);
    }
}

/// Reconcile one tile's membership and invalidate Appeal for its local district owners.
pub(crate) fn plot_changed(game: &mut Game, plot: PlotId) {
    let Some(tracking) = &mut game.systems.research_boosts.tracking else {
        return;
    };
    if tracking.listeners.is_none() || tracking.needs_standing_pass {
        return;
    }
    let owner = game
        .board
        .get(plot)
        .and_then(|tile| tile.owner.filter(|_| tile.improvement.is_some()));
    if let Some(index) = tracking.improvements.get_mut() {
        index.update(plot, owner);
    }
    if let Some(owner) = owner {
        mark(game, owner, Source::Improvements);
    }
    let mut neighbor_ids = [PlotId(0); 6];
    for site in std::iter::once(plot).chain(
        game.board
            .neighbors_into(plot, &mut neighbor_ids)
            .iter()
            .copied(),
    ) {
        if let Some((owner, kind)) = game
            .board
            .get(site)
            .and_then(|tile| game.districts.get(tile.district?))
            .and_then(|district| Some((game.cities.get(district.city)?.owner, district.kind)))
        {
            mark(game, owner, Source::DistrictAppeal(kind));
        }
    }
}

/// Pick work in the full pass's PlayerId order, including marks from earlier grants.
pub(crate) fn next_dirty_actor(game: &Game, after: Option<PlayerId>) -> Option<PlayerId> {
    let dirty = &game.systems.research_boosts.tracking.as_ref()?.dirty;
    match after {
        Some(actor) => dirty.range((Excluded(actor), Unbounded)).next(),
        None => dirty.first_key_value(),
    }
    .map(|(&actor, _)| actor)
}

pub(crate) fn apply_dirty(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<Boost> {
    let Some(tracking) = &mut game.systems.research_boosts.tracking else {
        return Vec::new();
    };
    let Some(dirty) = tracking.dirty.remove(&actor) else {
        return Vec::new();
    };
    let tracking = game
        .systems
        .research_boosts
        .tracking
        .as_ref()
        .expect("tracked pass");
    let listeners = tracking
        .listeners
        .as_ref()
        .expect("pending triggers have listeners");
    let eligible = eligible_with_sources(
        rules,
        game,
        actor,
        dirty.indices().map(|index| listeners.entries[index]),
        evaluate::PlotSources::Tracked(&tracking.improvements),
        Some(&tracking.counts),
    );
    grant_eligible(rules, game, actor, eligible)
}

/// Merge this actor's pending callbacks with the standing rows before evaluation.
/// Later writes to this actor must remain pending for the following pass.
pub(super) fn take_standing_selection(
    game: &mut Game,
    actor: PlayerId,
    anchor: bool,
) -> Option<TriggerSet> {
    let tracking = game.systems.research_boosts.tracking.as_mut()?;
    let pending = tracking.dirty.remove(&actor);
    if anchor {
        return None;
    }
    let mut selected = tracking.listeners.as_ref()?.standing;
    if let Some(pending) = pending {
        selected.union(pending);
    }
    Some(selected)
}

pub(super) fn standing_entries(
    game: &Game,
    selected: TriggerSet,
) -> impl Iterator<Item = catalog::Automatic> + '_ {
    let listeners = game
        .systems
        .research_boosts
        .tracking
        .as_ref()
        .and_then(|tracking| tracking.listeners.as_ref())
        .expect("standing selection has listeners");
    selected.indices().map(|index| listeners.entries[index])
}

/// Some completion paths write membership without dispatching semantic effects.
pub(crate) fn research_completed(game: &mut Game, actor: PlayerId, key: ResearchKey) {
    mark(game, actor, Source::Research(key));
}

/// Effects may grant another actor research immediately, before queued dispatch.
pub(crate) fn on_event(game: &mut Game, event: &GameEvent) {
    use Source as S;
    if game.systems.research_boosts.tracking.is_none() {
        return;
    }
    match event {
        GameEvent::ResearchCompleted { actor, key, .. } => research_completed(game, *actor, *key),
        GameEvent::GreatPersonRecruited { actor, class, .. } => {
            mark(game, *actor, S::GreatPeople);
            mark(game, *actor, S::GreatPersonClass(*class));
        }
        GameEvent::PantheonFounded { actor } => mark(game, *actor, S::Pantheon),
        GameEvent::ReligionFounded { actor, .. } => {
            mark(game, *actor, S::Religion);
            mark(game, *actor, S::ReligionCities);
        }
        GameEvent::CityFounded { actor, .. } => {
            mark(game, *actor, S::Population);
            mark(game, *actor, S::Districts);
        }
        GameEvent::CityCaptured { actor, .. } | GameEvent::CityLiberated { actor, .. } => {
            for source in [S::Population, S::Districts, S::ThemedBuilding] {
                mark(game, *actor, source);
            }
        }
        GameEvent::ProductionCompleted { actor, item, .. } => match item {
            Production::Unit(_) => mark(game, *actor, S::Units),
            Production::District { plot, .. } => {
                mark(game, *actor, S::Districts);
                plot_changed(game, *plot);
            }
            Production::Building(_) => mark(game, *actor, S::ThemedBuilding),
            Production::Wonder { plot, .. } => plot_changed(game, *plot),
            // System projects and repairs have multiple possible effects.
            Production::Project(_) | Production::Repair(_) => require_standing_pass(game),
        },
        GameEvent::ImprovementBuilt { plot, .. } | GameEvent::OutpostCleared { plot, .. } => {
            plot_changed(game, *plot);
        }
        GameEvent::TradeEstablished { .. }
        | GameEvent::ReligionConverted { .. }
        | GameEvent::ReligionCompleted { .. }
        | GameEvent::FoundingReligion { .. }
        | GameEvent::TheologicalCombat { .. }
        | GameEvent::UnitCreated { .. }
        | GameEvent::UnitKilled { .. }
        | GameEvent::TurnStarted { .. }
        | GameEvent::EraChanged { .. }
        | GameEvent::WarDeclared { .. }
        | GameEvent::UnitMoved { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DistrictKind;
    use crate::model::ImprovementKind;
    use crate::{
        content::stock_ruleset,
        model::{City, District, Improvement, Terrain},
        research_boosts::{Event, IndexedTriggers, TriggerPass, record},
        setup::{GameConfig, new_game},
    };

    fn fixture() -> (Ruleset, Game) {
        let rules = stock_ruleset();
        let game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        (rules, game)
    }

    #[test]
    fn stock_standing_pass_keeps_only_rows_without_complete_notifications() {
        let (rules, _) = fixture();
        let listeners = Listeners::new(&rules);
        let standing_keys: BTreeSet<_> = listeners
            .standing
            .indices()
            .map(|index| listeners.entries[index].key)
            .collect();
        assert_eq!(listeners.entries.len(), 62);
        assert_eq!(
            standing_keys,
            [
                CivicId::Conservation.into(),
                CivicId::CulturalHeritage.into(),
            ]
            .into_iter()
            .collect()
        );
        assert!(listeners.entries.iter().enumerate().all(|(index, entry)| {
            !matches!(entry.condition, Condition::AtLeast(Metric::Buildings(_), _))
                || !listeners.standing.contains(index)
        }));

        for (source, keys) in [
            (
                Source::Building(BuildingKind::University),
                vec![
                    TechnologyId::Astronomy.into(),
                    TechnologyId::Printing.into(),
                ],
            ),
            (Source::Pantheon, vec![CivicId::Mysticism.into()]),
            (Source::Religion, vec![CivicId::Theology.into()]),
            (Source::ReligionCities, vec![CivicId::ReformedChurch.into()]),
            (Source::MetMajor, vec![TechnologyId::Writing.into()]),
            (
                Source::MetCityState,
                vec![CivicId::PoliticalPhilosophy.into()],
            ),
            (
                Source::TradeRoutes,
                vec![
                    TechnologyId::Currency.into(),
                    CivicId::MedievalFaires.into(),
                ],
            ),
            (Source::Parks, vec![TechnologyId::Radio.into()]),
            (Source::Alliance, vec![CivicId::DiplomaticService.into()]),
            (Source::GreatPeople, vec![CivicId::Enlightenment.into()]),
            (
                Source::Government,
                vec![
                    TechnologyId::Castles.into(),
                    TechnologyId::Computers.into(),
                    CivicId::NearFutureGovernance.into(),
                ],
            ),
        ] {
            let selected: Vec<_> = listeners.by_source[&source]
                .indices()
                .map(|index| listeners.entries[index].key)
                .collect();
            assert_eq!(selected, keys);
            assert!(selected.iter().all(|key| !standing_keys.contains(key)));
        }
        for key in [
            CivicId::EarlyEmpire,
            CivicId::CivilService,
            CivicId::Urbanization,
        ] {
            assert!(
                !listeners
                    .entries
                    .iter()
                    .any(|entry| entry.key == key.into())
            );
        }
    }

    fn assert_dirty_matches_oracle(
        rules: &Ruleset,
        game: &mut Game,
        actor: PlayerId,
        keys: &[ResearchKey],
    ) {
        let mut oracle = game.clone();
        untrack(&mut oracle);
        let actual = apply_dirty(rules, game, actor);
        assert_eq!(actual, TriggerPass::new(rules).apply(&mut oracle, actor));
        assert_eq!(
            actual.iter().map(|boost| boost.key).collect::<Vec<_>>(),
            keys,
        );
        assert_eq!(
            serde_json::to_vec(game).unwrap(),
            serde_json::to_vec(&oracle).unwrap()
        );
    }

    #[test]
    fn reformed_church_follows_strict_city_majority_crossings_after_reload() {
        use crate::{model::Religion, religion};

        let (rules, mut game) = fixture();
        let founder = PlayerId(1);
        let second_holder = PlayerId(2);
        let faith = game.world.religions.insert(Religion {
            founder,
            ..Religion::default()
        });
        for actor in [founder, second_holder] {
            game.players.get_mut(actor).unwrap().religion = Some(faith);
        }
        let cities: Vec<_> = (0..6)
            .map(|_| {
                let city = game.cities.insert(City {
                    owner: second_holder,
                    population: 4,
                    ..City::default()
                });
                game.players
                    .get_mut(second_holder)
                    .unwrap()
                    .cities
                    .push(city);
                city
            })
            .collect();
        let sixth = cities[5];
        for &city in &cities[..5] {
            religion::force_majority(&mut game, city, faith);
        }
        religion::add_pressure(&mut game, sixth, faith, 200);
        let mut loaded: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        assert_eq!(
            religion::majority(loaded.cities.get(sixth).unwrap()),
            Some(faith)
        );
        assert_eq!(
            loaded.cities.get(sixth).unwrap().religion_followers[&faith],
            2
        );

        track(&mut loaded);
        assert!(begin_standing_pass(&rules, &mut loaded));
        let key = CivicId::ReformedChurch.into();
        for actor in [founder, second_holder] {
            let boosts = TriggerPass::new(&rules).apply_standing(&mut loaded, actor, true);
            assert!(!boosts.iter().any(|boost| boost.key == key));
        }
        let pending_events = loaded.flow.pending_events.len();
        religion::add_pressure(&mut loaded, sixth, faith, 1);
        assert_eq!(next_dirty_actor(&loaded, None), None);

        religion::add_pressure(&mut loaded, sixth, faith, 200);
        assert_eq!(
            religion::majority(loaded.cities.get(sixth).unwrap()),
            Some(faith)
        );
        assert_eq!(
            loaded.cities.get(sixth).unwrap().religion_followers[&faith],
            3
        );
        assert_eq!(loaded.flow.pending_events.len(), pending_events);
        assert_eq!(next_dirty_actor(&loaded, None), Some(founder));
        assert_eq!(
            next_dirty_actor(&loaded, Some(founder)),
            Some(second_holder)
        );
        for actor in [founder, second_holder] {
            assert_dirty_matches_oracle(&rules, &mut loaded, actor, &[key]);
        }
    }

    #[test]
    fn astronomy_follows_operating_universities_with_live_mountain_adjacency() {
        let (mut rules, mut game) = fixture();
        let actor = PlayerId(1);
        let new_owner = PlayerId(2);
        let key = TechnologyId::Astronomy.into();
        let plot = PlotId(0);
        let neighbors = game.board.neighbors(plot);
        for &neighbor in &neighbors {
            game.board.get_mut(neighbor).unwrap().terrain = Terrain::Grassland;
        }
        let mountain = neighbors[0];
        game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
        let city = game.cities.insert(City {
            owner: actor,
            ..City::default()
        });
        game.players.get_mut(actor).unwrap().cities.push(city);
        let district = game.districts.insert(District {
            city,
            plot,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);

        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));
        mark(&mut game, actor, Source::Districts);
        let selected = take_standing_selection(&mut game, actor, false).unwrap();
        assert!(standing_entries(&game, selected).all(|entry| entry.key != key));

        // Use the Madrasa alias and merge the exact callback into a scheduled pass.
        require_standing_pass(&mut game);
        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .install(BuildingKind::Madrasa);
        reconcile_buildings(&mut game);
        assert_eq!(next_dirty_actor(&game, None), Some(actor));
        assert!(!begin_standing_pass(&rules, &mut game));
        let mut oracle = game.clone();
        let result = TriggerPass::new(&rules).apply_standing(&mut game, actor, false);
        assert_eq!(result, TriggerPass::new(&rules).apply(&mut oracle, actor));
        assert_eq!(
            result.iter().map(|boost| boost.key).collect::<Vec<_>>(),
            [key]
        );

        // Repair schedules another callback, but Astronomy already has its boost.
        for pillaged in [true, false] {
            game.districts
                .get_mut(district)
                .unwrap()
                .buildings
                .set_pillaged(BuildingKind::Madrasa, pillaged);
            reconcile_buildings(&mut game);
            assert_dirty_matches_oracle(&rules, &mut game, actor, &[]);
        }

        // A city changes hands before the last neighboring Mountain disappears.
        game.cities.get_mut(city).unwrap().owner = new_owner;
        game.players
            .get_mut(actor)
            .unwrap()
            .cities
            .retain(|&id| id != city);
        game.players.get_mut(new_owner).unwrap().cities.push(city);
        reconcile_buildings(&mut game);
        assert_eq!(next_dirty_actor(&game, Some(actor)), Some(new_owner));
        game.board.get_mut(mountain).unwrap().terrain = Terrain::Coast;
        assert_dirty_matches_oracle(&rules, &mut game, actor, &[]);
        assert_dirty_matches_oracle(&rules, &mut game, new_owner, &[]);

        // A new session reads public edits to the terrain and replacement rules.
        let mut loaded: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        loaded.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
        let set_replacement = |rules: &mut Ruleset, base| {
            rules
                .unique_content
                .buildings
                .get_mut(BuildingKind::Madrasa)
                .unwrap()
                .replaces = Some(base);
        };
        set_replacement(&mut rules, BuildingKind::Market);

        track(&mut loaded);
        let anchor = begin_standing_pass(&rules, &mut loaded);
        assert!(anchor);
        assert!(
            TriggerPass::new(&rules)
                .apply_standing(&mut loaded, new_owner, anchor)
                .is_empty()
        );

        untrack(&mut loaded);
        set_replacement(&mut rules, BuildingKind::University);
        track(&mut loaded);
        let anchor = begin_standing_pass(&rules, &mut loaded);
        assert!(anchor);
        let indexed = IndexedTriggers::new(&rules);
        let result =
            TriggerPass::indexed(&rules, &indexed).apply_standing(&mut loaded, new_owner, anchor);
        assert_eq!(
            result.iter().map(|boost| boost.key).collect::<Vec<_>>(),
            [key]
        );
    }

    #[test]
    fn rapid_deployment_follows_foreign_construction_and_rebuilds_from_saved_history() {
        use crate::geography::{ContinentId, on_event};

        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let capital_plot = PlotId(0);
        let foreign_plot = PlotId(1);
        let capital = game.cities.insert(City {
            owner: actor,
            founder: actor,
            plot: capital_plot,
            ..City::default()
        });
        let player = game.players.get_mut(actor).unwrap();
        player.capital = Some(capital);
        player.cities.push(capital);
        for (plot, continent) in [
            (capital_plot, ContinentId(0)),
            (foreign_plot, ContinentId(1)),
        ] {
            game.systems.geography.continents.insert(plot, continent);
            game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                kind: ImprovementKind::Airstrip,
                pillaged: false,
            });
        }
        let built = |plot| GameEvent::ImprovementBuilt {
            actor,
            plot,
            kind: ImprovementKind::Airstrip,
        };

        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));
        on_event(&rules, &mut game, &built(capital_plot));
        assert_eq!(next_dirty_actor(&game, None), None);
        on_event(&rules, &mut game, &built(foreign_plot));
        assert_eq!(next_dirty_actor(&game, None), Some(actor));
        on_event(&rules, &mut game, &built(foreign_plot));
        game.board.get_mut(foreign_plot).unwrap().improvement = None;

        let key = CivicId::RapidDeployment.into();
        let mut loaded = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        assert_dirty_matches_oracle(&rules, &mut game, actor, &[key]);
        assert_eq!(next_dirty_actor(&game, None), None);

        track(&mut loaded);
        let anchor = begin_standing_pass(&rules, &mut loaded);
        assert!(anchor);
        let indexed = IndexedTriggers::new(&rules);
        let boosts =
            TriggerPass::indexed(&rules, &indexed).apply_standing(&mut loaded, actor, anchor);
        assert_eq!(
            boosts
                .into_iter()
                .map(|boost| boost.key)
                .collect::<Vec<_>>(),
            [key]
        );
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&loaded).unwrap()
        );
    }

    #[test]
    fn enlightenment_counts_each_actors_recruits_at_publication_even_after_retirement() {
        use crate::culture::{
            Class, grant_competition_person, initialize_people_races, retire_defeated_stock_people,
        };

        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let other = PlayerId(1);
        initialize_people_races(&rules, &mut game);
        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));

        grant_competition_person(&rules, &mut game, actor, Class::General).unwrap();
        grant_competition_person(&rules, &mut game, actor, Class::Engineer).unwrap();
        grant_competition_person(&rules, &mut game, other, Class::Scientist).unwrap();
        assert_dirty_matches_oracle(&rules, &mut game, actor, &[]);
        assert_dirty_matches_oracle(&rules, &mut game, other, &[]);

        retire_defeated_stock_people(&mut game, actor);
        assert_eq!(next_dirty_actor(&game, None), None);
        require_standing_pass(&mut game);
        grant_competition_person(&rules, &mut game, actor, Class::Merchant).unwrap();
        assert!(
            !game
                .players
                .get(actor)
                .unwrap()
                .boosted_civics
                .contains(&CivicId::Enlightenment)
        );
        let mut oracle = game.clone();
        assert!(!begin_standing_pass(&rules, &mut game));
        let indexed = IndexedTriggers::new(&rules);
        let pass = TriggerPass::indexed(&rules, &indexed);
        let boosts = pass.apply_standing(&mut game, actor, false);
        assert_eq!(boosts, TriggerPass::new(&rules).apply(&mut oracle, actor));
        assert_eq!(boosts.len(), 1);
        assert_eq!(boosts[0].key, CivicId::Enlightenment.into());
        assert_eq!(next_dirty_actor(&game, None), None);
    }

    #[test]
    fn enlightenment_first_pass_reads_a_raw_roster_after_clone() {
        use crate::culture::{Person, PersonDefId, PersonLocation};

        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));

        let mut snapshot = game.clone();
        for definition in [
            PersonDefId::Hypatia,
            PersonDefId::Aryabhata,
            PersonDefId::Euclid,
        ] {
            snapshot.systems.culture.people.push(Person {
                definition,
                owner: actor,
                charges: 0,
                location: PersonLocation::Retired,
                activations: 1,
                charge_grants: BTreeMap::new(),
            });
        }
        track(&mut snapshot);
        let anchor = begin_standing_pass(&rules, &mut snapshot);
        assert!(anchor);
        let indexed = IndexedTriggers::new(&rules);
        let pass = TriggerPass::indexed(&rules, &indexed);
        assert_eq!(
            pass.apply_standing(&mut snapshot, actor, anchor),
            [Boost {
                key: CivicId::Enlightenment.into(),
                civic: true
            }]
        );
    }

    #[test]
    fn city_state_first_meets_publish_a_distinct_contact_threshold() {
        let rules = stock_ruleset();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 3,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let actor = PlayerId(0);
        let city_states: Vec<_> = game
            .players
            .iter()
            .filter_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
            .collect();
        game.players.get_mut(actor).unwrap().met.clear();
        game.systems.diplomacy.first_meet_envoys.clear();
        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));

        for (index, &city_state) in city_states.iter().enumerate() {
            game.players.get_mut(city_state).unwrap().met.insert(actor);
            crate::diplomacy::on_players_met(&rules, &mut game, city_state, actor);
            assert_eq!(next_dirty_actor(&game, None), Some(actor));
            let keys = if index == 2 {
                &[CivicId::PoliticalPhilosophy.into()][..]
            } else {
                &[]
            };
            assert_dirty_matches_oracle(&rules, &mut game, actor, keys);
            crate::diplomacy::on_players_met(&rules, &mut game, city_state, actor);
            assert_eq!(next_dirty_actor(&game, None), None);
        }
    }

    #[test]
    fn removing_a_route_does_not_latch_the_four_route_threshold() {
        use crate::{
            ids::UnitId,
            trade::{Itinerary, Plan, TradeRoute, apply_plan, cancel},
        };

        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let other = PlayerId(1);
        let origin_plot = PlotId(0);
        let destination_plot = game.board.neighbors(origin_plot)[0];
        let origin = game.cities.insert(City {
            owner: actor,
            plot: origin_plot,
            ..Default::default()
        });
        let destination = game.cities.insert(City {
            owner: other,
            plot: destination_plot,
            ..Default::default()
        });
        let route = TradeRoute {
            owner: actor,
            origin,
            destination,
            trader: UnitId(u32::MAX),
            path: vec![],
            path_domains: vec![],
            path_index: 0,
            returning: false,
            elapsed_turns: 0,
            started_turn: None,
        };
        let removed = game.trade_routes.insert(route.clone());
        for _ in 0..3 {
            game.trade_routes.insert(route.clone());
        }
        game.trade_routes.insert(TradeRoute {
            owner: other,
            ..route
        });
        let trader = game.units.insert(crate::model::Unit {
            owner: actor,
            kind: UnitKind::Trader,
            plot: origin_plot,
            hp: 100,
            ..Default::default()
        });
        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));
        assert_eq!(standing_counts(&game).unwrap().routes(actor), 4);

        cancel(&mut game, removed);
        cancel(&mut game, removed);
        assert_eq!(standing_counts(&game).unwrap().routes(actor), 3);
        assert_eq!(standing_counts(&game).unwrap().routes(other), 1);
        assert_dirty_matches_oracle(&rules, &mut game, actor, &[TechnologyId::Currency.into()]);

        apply_plan(
            &rules,
            &mut game,
            actor,
            Plan::Establish {
                trader,
                origin,
                destination,
                itinerary: Itinerary {
                    path: vec![origin_plot, destination_plot],
                    domains: vec![crate::trade::RouteDomain::Land],
                },
            },
        );
        assert_eq!(standing_counts(&game).unwrap().routes(actor), 4);
        assert_dirty_matches_oracle(&rules, &mut game, actor, &[CivicId::MedievalFaires.into()]);
    }

    #[test]
    fn alliance_expiration_refreshes_both_members_of_a_loaded_relationship() {
        let (rules, mut game) = fixture();
        let a = PlayerId(0);
        let b = PlayerId(1);
        game.diplomacy.relation_mut(a, b).alliance = true;
        let saved = serde_json::to_vec(&game).unwrap();
        let mut game: Game = serde_json::from_slice(&saved).unwrap();
        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));
        assert!(standing_counts(&game).unwrap().allied(a));
        assert!(standing_counts(&game).unwrap().allied(b));

        // A flag without a supporting treaty is cleared by round settlement.
        crate::diplomacy::settle_round_relations(&rules, &mut game);
        assert!(!game.diplomacy.relation(a, b).unwrap().alliance);
        assert!(!standing_counts(&game).unwrap().allied(a));
        assert!(!standing_counts(&game).unwrap().allied(b));
        assert_eq!(next_dirty_actor(&game, None), Some(a));
        assert_eq!(next_dirty_actor(&game, Some(a)), Some(b));
        assert_dirty_matches_oracle(&rules, &mut game, a, &[]);
        assert_dirty_matches_oracle(&rules, &mut game, b, &[]);
    }

    #[test]
    fn a_transferred_park_counts_for_the_recipient_only() {
        let (rules, mut game) = fixture();
        let from = PlayerId(0);
        let to = PlayerId(1);
        let site = game
            .board
            .ids()
            .find(|&plot| {
                let tile = game.board.get(plot).unwrap();
                tile.terrain == Terrain::Grassland && tile.city.is_none()
            })
            .unwrap();
        let city = crate::lifecycle::insert_city(
            &mut game,
            City {
                owner: from,
                founder: from,
                population: 1,
                plot: site,
                territory: BTreeSet::from([site]),
                ..City::default()
            },
        );
        let tile = game.board.get_mut(site).unwrap();
        tile.owner = Some(from);
        tile.city = Some(city);
        game.systems.culture.parks.push(crate::culture::Park {
            city,
            plots: [site; 4],
        });
        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));

        crate::lifecycle::CityTransfer::prepare(&rules, &game, city, to)
            .unwrap()
            .apply(&rules, &mut game);
        assert_eq!(standing_counts(&game).unwrap().parks(from), 0);
        assert_eq!(standing_counts(&game).unwrap().parks(to), 1);
        assert_dirty_matches_oracle(&rules, &mut game, from, &[]);
        assert_dirty_matches_oracle(&rules, &mut game, to, &[TechnologyId::Radio.into()]);
    }

    #[test]
    fn a_cloned_game_reestablishes_standing_truth_after_raw_edits() {
        let (rules, mut tracked) = fixture();
        let actor = PlayerId(0);
        let other = PlayerId(1);
        track(&mut tracked);
        assert!(begin_standing_pass(&rules, &mut tracked));

        let mut snapshot = tracked.clone();
        snapshot.diplomacy.relation_mut(actor, other).alliance = true;
        assert!(standing_counts(&snapshot).is_none());
        assert!(needs_standing_pass(&snapshot));
        assert_eq!(
            TriggerPass::new(&rules)
                .apply_standing(&mut snapshot, actor, false)
                .iter()
                .map(|boost| boost.key)
                .collect::<Vec<_>>(),
            [CivicId::DiplomaticService.into()]
        );
    }

    #[test]
    fn compound_conditions_subscribe_to_each_input_and_keep_incomplete_dependencies() {
        let mut sources = Vec::new();
        assert!(dependencies(
            &Condition::All(vec![Condition::Alliance, Condition::Pantheon]),
            &mut |source| sources.push(source),
        ));
        assert_eq!(sources, [Source::Alliance, Source::Pantheon]);
        sources.clear();
        assert!(!dependencies(
            &Condition::All(vec![Condition::WorldWonder, Condition::Religion]),
            &mut |source| sources.push(source),
        ));
        assert_eq!(sources, [Source::Religion]);
    }

    #[test]
    fn conservative_pass_keeps_credited_replacement_kills_and_catalog_order() {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let other = PlayerId(1);
        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));
        require_standing_pass(&mut game);
        for _ in 0..3 {
            record(
                &mut game,
                actor,
                Event::CombatKill {
                    attacker_kind: UnitKind::Hoplite,
                    attacker_class: crate::rules::UnitClass::AntiCavalry,
                    victim_kind: UnitKind::Fighter,
                    victim_class: crate::rules::UnitClass::AirFighter,
                    victim_barbarian: true,
                },
            );
        }
        record(
            &mut game,
            other,
            Event::Occurred(Historical::DeclarationOfWarReceived),
        );

        let mut oracle = game.clone();
        untrack(&mut oracle);
        let oracle_pass = TriggerPass::new(&rules);
        let indexed = crate::research_boosts::IndexedTriggers::new(&rules);
        let pass = TriggerPass::indexed(&rules, &indexed);
        assert!(!begin_standing_pass(&rules, &mut game));
        assert_eq!(
            pass.apply_standing(&mut game, actor, false),
            oracle_pass.apply(&mut oracle, actor),
        );
        assert_eq!(
            pass.apply_standing(&mut game, other, false),
            oracle_pass.apply(&mut oracle, other),
        );
        let player = game.players.get(actor).unwrap();
        assert!(
            player
                .boosted_techs
                .contains(&TechnologyId::MilitaryTactics)
        );
        assert!(
            player
                .boosted_techs
                .contains(&TechnologyId::GuidanceSystems)
        );
        assert!(player.boosted_techs.contains(&TechnologyId::BronzeWorking));
        assert!(!player.boosted_civics.contains(&CivicId::DefensiveTactics));
        assert!(
            game.players
                .get(other)
                .unwrap()
                .boosted_civics
                .contains(&CivicId::DefensiveTactics)
        );
        assert_eq!(next_dirty_actor(&game, None), None);
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&oracle).unwrap()
        );
    }

    #[test]
    fn a_fresh_anchor_reads_membership_even_without_its_definition() {
        let (mut rules, mut game) = fixture();
        rules.civics.remove(&CivicId::Feudalism.into());
        let actor = PlayerId(0);
        let player = game.players.get_mut(actor).unwrap();
        player.civics.insert(CivicId::Feudalism);
        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));
        let indexed = crate::research_boosts::IndexedTriggers::new(&rules);
        let pass = TriggerPass::indexed(&rules, &indexed);
        assert!(
            pass.apply_standing(&mut game, actor, true)
                .iter()
                .any(|boost| boost.key == TechnologyId::Stirrups.into())
        );
        assert!(!needs_standing_pass(&game));
        assert!(pass.apply_standing(&mut game, actor, false).is_empty());
    }

    #[test]
    fn tracked_history_uses_only_affected_actors_and_candidates_in_catalog_order() {
        let (rules, mut game) = fixture();
        let actor = PlayerId(1);
        track(&mut game);
        begin_standing_pass(&rules, &mut game);
        let before = serde_json::to_string(&game).unwrap();

        let events = [
            Event::Occurred(Historical::CampCleared),
            Event::WonderCompleted { era: Era::Future },
            Event::Occurred(Historical::NaturalWonderDiscovered),
        ];
        let mut full: Game = serde_json::from_str(&before).unwrap();
        assert!(needs_standing_pass(&full));
        for event in events {
            record(&mut full, actor, event.clone());
            record(&mut game, actor, event);
        }
        assert_eq!(next_dirty_actor(&game, None), Some(actor));
        assert_eq!(next_dirty_actor(&game, Some(actor)), None);
        let actual = apply_dirty(&rules, &mut game, actor);
        let expected = TriggerPass::new(&rules).apply(&mut full, actor);
        assert_eq!(
            actual.iter().map(|boost| boost.key).collect::<Vec<_>>(),
            [
                ResearchKey::Technology(TechnologyId::Astrology),
                ResearchKey::Civic(CivicId::MilitaryTradition)
            ]
        );
        assert_eq!(actual, expected);
        assert_eq!(next_dirty_actor(&game, None), None);
        assert!(improvement_index(&game).is_none());
        assert_eq!(
            serde_json::to_string(&game).unwrap(),
            serde_json::to_string(&full).unwrap()
        );
    }

    fn improvement_index(game: &Game) -> Option<&ImprovementIndex> {
        game.systems
            .research_boosts
            .tracking
            .as_ref()?
            .improvements
            .get()
    }

    #[test]
    fn tracked_building_completion_checks_the_replacement_family_in_catalog_order() {
        use crate::engine::ProductionSource;

        let (mut rules, mut game) = fixture();
        let actor = PlayerId(1);
        rules.unique_content.buildings.insert(
            BuildingKind::Madrasa,
            crate::civilization::UniqueBuilding {
                constructible: true,
                civilization: None,
                leader: None,
                replaces: Some(BuildingKind::Market),
            },
        );
        let city = game.cities.insert(City {
            owner: actor,
            ..City::default()
        });
        game.players.get_mut(actor).unwrap().cities.push(city);
        let mut district = District {
            city,
            ..District::default()
        };
        district.buildings.install(BuildingKind::Market);
        let first = game.districts.insert(district);
        let second = game.districts.insert(District {
            city,
            ..District::default()
        });
        game.cities
            .get_mut(city)
            .unwrap()
            .districts
            .extend([first, second]);
        track(&mut game);
        begin_standing_pass(&rules, &mut game);

        game.districts
            .get_mut(second)
            .unwrap()
            .buildings
            .install(BuildingKind::Madrasa);
        assert_eq!(
            {
                let listeners = Listeners::new(&rules);
                listeners.by_source[&Source::Building(BuildingKind::Madrasa)]
                    .indices()
                    .map(|index| listeners.entries[index].key)
                    .collect::<Vec<_>>()
            },
            [CivicId::Guilds.into()]
        );
        on_event(
            &mut game,
            &GameEvent::ProductionCompleted {
                actor,
                city,
                item: Production::Building(BuildingKind::Madrasa),
                source: ProductionSource::Production,
                plaza_legacy_resolved: false,
            },
        );
        reconcile_buildings(&mut game);
        record(
            &mut game,
            actor,
            Event::Occurred(Historical::NaturalWonderDiscovered),
        );
        let mut full = game.clone();
        let actual = apply_dirty(&rules, &mut game, actor);
        assert_eq!(actual, TriggerPass::new(&rules).apply(&mut full, actor));
        assert_eq!(
            actual.iter().map(|boost| boost.key).collect::<Vec<_>>(),
            [TechnologyId::Astrology.into(), CivicId::Guilds.into()]
        );
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&full).unwrap()
        );
    }

    #[test]
    fn building_count_notifies_after_district_repair_transfer_and_removal() {
        use crate::production::ConstructionStatus;

        let (rules, mut game) = fixture();
        let old_owner = PlayerId(1);
        let new_owner = PlayerId(2);
        let transferred = game.cities.insert(City {
            owner: old_owner,
            ..City::default()
        });
        let destination = game.cities.insert(City {
            owner: new_owner,
            ..City::default()
        });
        game.players
            .get_mut(old_owner)
            .unwrap()
            .cities
            .push(transferred);
        game.players
            .get_mut(new_owner)
            .unwrap()
            .cities
            .push(destination);
        let mut district = District {
            city: transferred,
            construction: ConstructionStatus::Placed,
            ..District::default()
        };
        district.buildings.install(BuildingKind::Market);
        let moved = game.districts.insert(district);
        game.cities
            .get_mut(transferred)
            .unwrap()
            .districts
            .push(moved);
        let mut district = District {
            city: destination,
            ..District::default()
        };
        district.buildings.install(BuildingKind::Market);
        let second = game.districts.insert(district);
        game.cities
            .get_mut(destination)
            .unwrap()
            .districts
            .push(second);

        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));
        let markets = |game: &Game, actor| {
            game.operating_building_districts()
                .unwrap()
                .count(actor, BuildingKind::Market.membership_bit())
        };
        assert_eq!(markets(&game, old_owner), 0);
        assert_eq!(markets(&game, new_owner), 1);
        game.districts.get_mut(moved).unwrap().construction = ConstructionStatus::Complete;
        reconcile_buildings(&mut game);
        assert_eq!(markets(&game, old_owner), 1);
        assert_dirty_matches_oracle(&rules, &mut game, old_owner, &[]);

        for pillaged in [true, false] {
            game.districts
                .get_mut(moved)
                .unwrap()
                .buildings
                .set_pillaged(BuildingKind::Market, pillaged);
            reconcile_buildings(&mut game);
            assert_eq!(markets(&game, old_owner), u32::from(!pillaged));
            assert_eq!(next_dirty_actor(&game, None), Some(old_owner));
            assert_dirty_matches_oracle(&rules, &mut game, old_owner, &[]);
        }
        game.districts.get_mut(moved).unwrap().set_pillaged(true);
        reconcile_buildings(&mut game);
        assert_eq!(markets(&game, old_owner), 0);
        assert_dirty_matches_oracle(&rules, &mut game, old_owner, &[]);
        game.districts.get_mut(moved).unwrap().set_pillaged(false);
        reconcile_buildings(&mut game);
        assert_eq!(markets(&game, old_owner), 1);
        assert_dirty_matches_oracle(&rules, &mut game, old_owner, &[]);

        game.cities.get_mut(transferred).unwrap().owner = new_owner;
        game.players
            .get_mut(old_owner)
            .unwrap()
            .cities
            .retain(|&city| city != transferred);
        game.players
            .get_mut(new_owner)
            .unwrap()
            .cities
            .push(transferred);
        reconcile_buildings(&mut game);
        assert_eq!(markets(&game, old_owner), 0);
        assert_eq!(markets(&game, new_owner), 2);
        assert_eq!(next_dirty_actor(&game, None), Some(old_owner));
        assert_eq!(next_dirty_actor(&game, Some(old_owner)), Some(new_owner));
        assert_dirty_matches_oracle(&rules, &mut game, old_owner, &[]);
        assert_dirty_matches_oracle(&rules, &mut game, new_owner, &[CivicId::Guilds.into()]);

        game.cities.get_mut(transferred).unwrap().districts.clear();
        reconcile_buildings(&mut game);
        assert_eq!(markets(&game, new_owner), 1);
        game.districts.get_mut(moved).unwrap().city = destination;
        game.cities
            .get_mut(destination)
            .unwrap()
            .districts
            .push(moved);
        reconcile_buildings(&mut game);
        assert_eq!(markets(&game, new_owner), 2);
        game.districts.remove(second);
        reconcile_buildings(&mut game);
        assert_eq!(markets(&game, new_owner), 1);
        game.cities.remove(destination);
        reconcile_buildings(&mut game);
        assert_eq!(markets(&game, new_owner), 0);
        assert_dirty_matches_oracle(&rules, &mut game, new_owner, &[]);
    }

    #[test]
    fn operating_building_families_deduplicate_districts_after_clone_and_load() {
        let (mut rules, mut game) = fixture();
        let actor = PlayerId(1);
        for (kind, base) in [
            (BuildingKind::Madrasa, BuildingKind::OilPowerPlant),
            (BuildingKind::NavigationSchool, BuildingKind::Madrasa),
        ] {
            rules.unique_content.buildings.insert(
                kind,
                crate::civilization::UniqueBuilding {
                    constructible: true,
                    civilization: None,
                    leader: None,
                    replaces: Some(base),
                },
            );
        }
        let city = game.cities.insert(City {
            owner: actor,
            ..City::default()
        });
        game.players.get_mut(actor).unwrap().cities.push(city);
        let mut district = District {
            city,
            ..District::default()
        };
        for kind in [
            BuildingKind::OilPowerPlant,
            BuildingKind::CoalPowerPlant,
            BuildingKind::Madrasa,
            BuildingKind::NavigationSchool,
        ] {
            district.buildings.install(kind);
        }
        let district = game.districts.insert(district);
        game.cities.get_mut(city).unwrap().districts.push(district);
        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));
        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged(BuildingKind::OilPowerPlant, true);
        let wire = serde_json::to_vec(&game).unwrap();
        for mut branch in [game.clone(), serde_json::from_slice(&wire).unwrap()] {
            assert!(branch.operating_building_districts().is_none());
            track(&mut branch);
            assert!(begin_standing_pass(&rules, &mut branch));
            let actor_state = branch.players.get(actor).unwrap();
            let evaluation = evaluate::Evaluation::new(
                &rules,
                &branch,
                actor,
                actor_state,
                evaluate::PlotSources::Board,
                None,
            );
            let selected = evaluate::Evaluation::new(
                &rules,
                &branch,
                actor,
                actor_state,
                evaluate::PlotSources::Board,
                None,
            )
            .with_standing_counts(standing_counts(&branch));
            for (metric, threshold, expected) in [
                (Metric::PowerPlants, 1, true),
                (Metric::PowerPlants, 2, false),
                (Metric::Buildings(BuildingKind::OilPowerPlant), 1, true),
                (Metric::Buildings(BuildingKind::OilPowerPlant), 2, false),
                (Metric::Buildings(BuildingKind::Madrasa), 1, false),
            ] {
                let condition = Condition::AtLeast(metric, threshold);
                assert_eq!(evaluate::matches(&evaluation, &condition), expected);
                assert_eq!(evaluate::matches(&selected, &condition), expected);
            }
            assert_eq!(serde_json::to_vec(&branch).unwrap(), wire);
        }
    }

    #[test]
    fn many_implicit_building_aliases_keep_one_count_per_operating_district() {
        let (mut rules, mut game) = fixture();
        let actor = PlayerId(1);
        let base = BuildingKind::University;
        let aliases: Vec<_> = BuildingKind::ALL
            .iter()
            .copied()
            .filter(|&kind| kind != base)
            .collect();
        for &kind in &aliases {
            rules.buildings.remove(kind);
            rules.unique_content.buildings.insert(
                kind,
                crate::civilization::UniqueBuilding {
                    constructible: false,
                    civilization: None,
                    leader: None,
                    replaces: Some(base),
                },
            );
        }
        let city = game.cities.insert(City {
            owner: actor,
            ..City::default()
        });
        game.players.get_mut(actor).unwrap().cities.push(city);
        let mountain = game.board.neighbors(PlotId(0))[0];
        game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;

        let mut districts = Vec::new();
        for (offset, &kind) in aliases.iter().enumerate() {
            let mut district = District {
                city,
                ..District::default()
            };
            district.buildings.install(kind);
            if offset % 2 == 0 {
                district.buildings.install(base);
            }
            districts.push(game.districts.insert(district));
        }
        // The game can store its links in a different order than district IDs.
        game.cities
            .get_mut(city)
            .unwrap()
            .districts
            .extend(districts.iter().rev().copied());

        track(&mut game);
        assert!(begin_standing_pass(&rules, &mut game));
        let assert_counts = |game: &Game, count| {
            let player = game.players.get(actor).unwrap();
            for standing in [None, standing_counts(game)] {
                let evaluation = evaluate::Evaluation::new(
                    &rules,
                    game,
                    actor,
                    player,
                    evaluate::PlotSources::Board,
                    None,
                )
                .with_standing_counts(standing);
                assert_eq!(evaluation.operating_building_count(base), count);
                assert!(evaluate::matches(
                    &evaluation,
                    &Condition::UniversityByMountain
                ));
            }
        };
        assert_counts(&game, districts.len() as u32);

        let first = aliases[0];
        let order = |game: &Game| {
            game.operating_building_districts()
                .unwrap()
                .districts(actor, first.membership_bit() | base.membership_bit())
                .collect::<Vec<_>>()
        };
        let base_districts: Vec<_> = districts.iter().step_by(2).copied().collect();
        assert_eq!(
            order(&game),
            std::iter::once(districts[0])
                .chain(base_districts.iter().copied())
                .collect::<Vec<_>>()
        );
        game.districts
            .get_mut(districts[0])
            .unwrap()
            .buildings
            .set_pillaged(first, true);
        reconcile_buildings(&mut game);
        assert_eq!(order(&game), base_districts);
        assert_counts(&game, districts.len() as u32);

        let last = districts.pop().unwrap();
        let district = game.districts.get_mut(last).unwrap();
        district.pillaged = true;
        reconcile_buildings(&mut game);
        assert_counts(&game, districts.len() as u32);

        let wire = serde_json::to_vec(&game).unwrap();
        for mut branch in [game.clone(), serde_json::from_slice(&wire).unwrap()] {
            assert!(branch.operating_building_districts().is_none());
            assert_counts(&branch, districts.len() as u32);
            track(&mut branch);
            assert!(begin_standing_pass(&rules, &mut branch));
            assert_counts(&branch, districts.len() as u32);
            assert_eq!(serde_json::to_vec(&branch).unwrap(), wire);
        }
    }

    #[test]
    fn plot_owner_refresh_does_not_dispatch_improvement_creation_boosts() {
        let (rules, mut game) = fixture();
        let actor = PlayerId(1);
        let plots = [PlotId(1), PlotId(15), PlotId(42)];
        for plot in plots {
            game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                kind: ImprovementKind::Mine,
                pillaged: false,
            });
        }
        track(&mut game);
        begin_standing_pass(&rules, &mut game);

        for plot in plots {
            crate::lifecycle::set_plot_owner(&mut game, plot, Some(actor));
        }
        let plot = plots[2];
        game.systems.air.fallout.insert(plot, game.turn + 1);
        plot_changed(&mut game, plot);
        assert!(improvement_index(&game).is_none());
        assert_eq!(next_dirty_actor(&game, None), None);
        assert!(apply_dirty(&rules, &mut game, actor).is_empty());
        assert!(
            !game
                .players
                .get(actor)
                .unwrap()
                .boosted_techs
                .contains(&TechnologyId::Apprenticeship)
        );

        crate::lifecycle::set_plot_owner(&mut game, plot, None);
        let replacement = PlotId(43);
        game.board.get_mut(replacement).unwrap().improvement =
            game.board.get(plot).unwrap().improvement.clone();
        crate::lifecycle::set_plot_owner(&mut game, replacement, Some(actor));
        assert!(apply_dirty(&rules, &mut game, actor).is_empty());
        assert!(
            !game
                .players
                .get(actor)
                .unwrap()
                .boosted_techs
                .contains(&TechnologyId::Apprenticeship)
        );
        crate::research_boosts::improvement_created(&rules, &mut game, replacement);
        assert!(
            game.players
                .get(actor)
                .unwrap()
                .boosted_techs
                .contains(&TechnologyId::Apprenticeship)
        );
    }

    #[test]
    fn removing_a_mine_can_trigger_a_neighbors_neighborhood_inspiration() {
        let (rules, mut game) = fixture();
        let owner = PlayerId(1);
        let site = game
            .board
            .ids()
            .find(|&plot| {
                game.board.get(plot).unwrap().terrain == Terrain::Grassland
                    && crate::geography::natural_wonder_at(&game, plot).is_none()
            })
            .unwrap();
        let mine = game
            .board
            .neighbors(site)
            .into_iter()
            .find(|&plot| crate::geography::natural_wonder_at(&game, plot).is_none())
            .unwrap();
        let city = crate::lifecycle::insert_city(
            &mut game,
            City {
                owner,
                founder: owner,
                plot: site,
                territory: BTreeSet::from([site]),
                ..City::default()
            },
        );
        let neighborhood = game.districts.insert(District {
            city,
            kind: DistrictKind::Neighborhood,
            plot: site,
            ..District::default()
        });
        game.cities
            .get_mut(city)
            .unwrap()
            .districts
            .push(neighborhood);
        game.board.get_mut(site).unwrap().district = Some(neighborhood);
        let tile = game.board.get_mut(mine).unwrap();
        tile.owner = Some(PlayerId(0));
        tile.improvement = Some(Improvement {
            kind: ImprovementKind::Mine,
            pillaged: false,
        });
        let adjustment = 3 - crate::geography::appeal_value(&game, site);
        game.board.get_mut(site).unwrap().appeal += adjustment;
        assert_eq!(crate::geography::appeal_value(&game, site), 3);
        track(&mut game);
        begin_standing_pass(&rules, &mut game);

        game.board.get_mut(mine).unwrap().improvement = None;
        plot_changed(&mut game, mine);
        assert_eq!(next_dirty_actor(&game, None), Some(owner));
        let mut full = game.clone();
        let actual = apply_dirty(&rules, &mut game, owner);
        assert_eq!(actual, TriggerPass::new(&rules).apply(&mut full, owner));
        assert_eq!(
            actual,
            [Boost {
                key: ResearchKey::Civic(CivicId::Conservation),
                civic: true
            }]
        );
    }

    #[test]
    fn research_keys_produced_later_in_actor_order_can_enter_the_current_pass() {
        let (rules, mut game) = fixture();
        let earlier = PlayerId(0);
        let later = PlayerId(1);
        track(&mut game);
        begin_standing_pass(&rules, &mut game);
        for actor in [later, earlier] {
            crate::engine::grant_research(
                &rules,
                &mut game,
                actor,
                &ResearchKey::Technology(TechnologyId::Construction),
                false,
            )
            .unwrap();
            on_event(
                &mut game,
                &GameEvent::ResearchCompleted {
                    actor,
                    key: ResearchKey::Technology(TechnologyId::Construction),
                    civic: false,
                },
            );
        }
        assert_eq!(next_dirty_actor(&game, Some(earlier)), Some(later));
        let actual = apply_dirty(&rules, &mut game, later);
        assert_eq!(
            actual,
            [Boost {
                key: ResearchKey::Civic(CivicId::GamesAndRecreation),
                civic: true
            }]
        );
        assert_eq!(next_dirty_actor(&game, Some(earlier)), None);
        assert_eq!(next_dirty_actor(&game, None), Some(earlier));
    }
}
