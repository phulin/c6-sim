use super::{
    Boost, Condition, Historical, Metric, catalog, eligible_with_sources, evaluate, grant_eligible,
};
use crate::research::{
    ResearchKey,
    membership::{CivicId, TechnologyId},
};
use crate::{
    engine::{GameEvent, Production},
    ids::{PlayerId, PlotId},
    model::{BuildingKind, DistrictKind, Era, Game, UnitKind},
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
    Buildings,
    Building(BuildingKind),
    Districts,
    Improvements,
    Population,
    Contacts,
    TradeRoutes,
    ReligionCities,
    Pantheon,
    Religion,
    Alliance,
    Government,
    GreatPeople,
    GreatPersonClass(crate::culture::Class),
    Parks,
    ThemedBuilding,
    DistrictAppeal(DistrictKind),
    ForeignAirfield,
}

fn dependencies(condition: &Condition, add: &mut impl FnMut(Source)) {
    use Metric as M;
    use Source as S;
    match condition {
        Condition::AtLeast(M::Buildings(kind), _) => {
            add(S::Buildings);
            add(S::Building(*kind));
        }
        Condition::AtLeast(M::PowerPlants, _) => {
            add(S::Buildings);
            for kind in [
                BuildingKind::CoalPowerPlant,
                BuildingKind::OilPowerPlant,
                BuildingKind::NuclearPowerPlant,
            ] {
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
            M::MetMajors | M::MetCityStates => S::Contacts,
            M::TradeRoutes | M::ForeignTradeRoutes => S::TradeRoutes,
            M::ReligionCities => S::ReligionCities,
            M::GreatPeople => S::GreatPeople,
            M::GreatPeopleClass(class) => S::GreatPersonClass(*class),
            M::Artifacts | M::Works => S::ThemedBuilding,
            M::Parks => S::Parks,
            M::GovernmentSlots | M::GovernmentTier | M::Policies => S::Government,
        }),
        Condition::Technology(key) => add(S::Research((*key).into())),
        Condition::Civic(key) => add(S::Research((*key).into())),
        Condition::Pantheon => add(S::Pantheon),
        Condition::Religion => add(S::Religion),
        Condition::Alliance => add(S::Alliance),
        Condition::WorldWonder => {}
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
            add(S::Districts);
            add(S::Buildings);
            add(S::Building(BuildingKind::University));
        }
        Condition::BreathtakingNeighborhood => {
            add(S::Districts);
            add(S::DistrictAppeal(DistrictKind::Neighborhood));
        }
        Condition::ForeignContinentAirfield => add(S::ForeignAirfield),
        Condition::ThemedBuilding => add(S::ThemedBuilding),
        Condition::All(children) => {
            for child in children {
                dependencies(child, add);
            }
        }
        Condition::ResourceImprovementEvent { .. }
        | Condition::ExternalOnly(_)
        | Condition::Unavailable(_) => {}
    }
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

    pub(super) fn batch(self, index: usize) -> u128 {
        self.0[index]
    }

    pub(super) fn contains(self, index: usize) -> bool {
        let bits = u128::BITS as usize;
        self.batch(index / bits) & (1 << (index % bits)) != 0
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
}

impl From<catalog::RecordedInput> for Source {
    fn from(input: catalog::RecordedInput) -> Self {
        use catalog::RecordedInput::*;
        match input {
            HasResearch(key) => Self::Research(key),
            KilledUnitWith(unit) => Self::Killer(unit),
            KilledUnit(unit) => Self::Victim(unit),
            KilledBarbarian => Self::Historical(Historical::BarbarianKills),
            Occurred(event) => Self::Historical(event),
        }
    }
}

impl Listeners {
    fn new(rules: &Ruleset) -> Self {
        let entries: Vec<_> = catalog::publication(rules).collect();
        let mut by_source = BTreeMap::<_, TriggerSet>::new();
        let mut standing = TriggerSet::default();
        for (index, entry) in entries.iter().enumerate() {
            let mut subscribe = |source| by_source.entry(source).or_default().insert(index);
            if let Some(input) = entry.recorded_input() {
                subscribe(input.into());
            } else {
                standing.insert(index);
                dependencies(entry.condition, &mut subscribe);
            }
        }

        // Compile replacement identities into the notification lookup. The
        // condition still uses the same replacement semantics as the oracle.
        let canonical = by_source.clone();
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
            .chain(BuildingKind::ALL.iter().copied().map(|kind| {
                (
                    Source::Building(kind),
                    Source::Building(evaluate::building_base(rules, kind)),
                )
            }))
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
        }
    }
}

/// Derived data maintained only while an exclusive runner owns all mutations.
#[derive(Clone, Debug, Default)]
pub(crate) struct TrackedInputs {
    listeners: Option<Arc<Listeners>>,
    needs_standing_pass: bool,
    dirty: BTreeMap<PlayerId, TriggerSet>,
    improvements: OnceLock<ImprovementIndex>,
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

pub(crate) fn track(game: &mut Game) {
    game.systems.research_boosts.tracking = Some(TrackedInputs::default());
}

pub(crate) fn untrack(game: &mut Game) {
    game.systems.research_boosts.tracking = None;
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
    if tracking.listeners.is_none() {
        tracking.listeners = Some(Arc::new(Listeners::new(rules)));
        true
    } else {
        false
    }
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
    // A scheduled snapshot pass already visits the standing subset. Recorded
    // inputs must stay pending so they can enter that pass in catalog order.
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
        GameEvent::ReligionConverted { religion, .. } => {
            if let Some(founder) = game.world.religions.get(*religion).map(|r| r.founder) {
                mark(game, founder, S::ReligionCities);
            }
        }
        GameEvent::CityFounded { actor, .. } => {
            mark(game, *actor, S::Population);
            mark(game, *actor, S::Buildings);
            mark(game, *actor, S::Districts);
        }
        GameEvent::CityCaptured { actor, .. } | GameEvent::CityLiberated { actor, .. } => {
            for source in [
                S::Population,
                S::Buildings,
                S::Districts,
                S::Parks,
                S::ThemedBuilding,
            ] {
                mark(game, *actor, source);
            }
        }
        GameEvent::ProductionCompleted { actor, item, .. } => match item {
            Production::Unit(_) => mark(game, *actor, S::Units),
            Production::District { plot, .. } => {
                mark(game, *actor, S::Districts);
                plot_changed(game, *plot);
            }
            Production::Building(kind) => {
                mark(game, *actor, S::Building(*kind));
                mark(game, *actor, S::ThemedBuilding);
            }
            Production::Wonder { plot, .. } => plot_changed(game, *plot),
            // System projects and repairs have multiple possible effects.
            Production::Project(_) | Production::Repair(_) => require_standing_pass(game),
        },
        GameEvent::TradeEstablished { actor, .. } => mark(game, *actor, S::TradeRoutes),
        GameEvent::ImprovementBuilt { plot, .. } | GameEvent::OutpostCleared { plot, .. } => {
            plot_changed(game, *plot);
        }
        GameEvent::ReligionCompleted { .. }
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
        research_boosts::{Event, TriggerPass, record},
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
    fn stock_listeners_skip_only_the_recorded_rows_in_a_conservative_pass() {
        use catalog::RecordedInput::*;

        let (rules, _) = fixture();
        let listeners = Listeners::new(&rules);
        let mut work = [0; 4];
        for (index, entry) in listeners.entries.iter().enumerate() {
            let category = match entry.recorded_input() {
                Some(HasResearch(_)) => 0,
                Some(KilledUnitWith(_) | KilledUnit(_) | KilledBarbarian) => 1,
                Some(Occurred(_)) => 2,
                None => 3,
            };
            work[category] += 1;
            assert_eq!(listeners.standing.contains(index), category == 3);
        }
        assert_eq!(&work[..3], &[10, 7, 7]);
        assert!(work[3] > 0);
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
