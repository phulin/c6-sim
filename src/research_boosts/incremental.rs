use super::{
    Boost, Condition, Historical, Metric, catalog, eligible_with_sources, evaluate, grant_eligible,
};
use crate::{
    engine::{GameEvent, Production},
    ids::{PlayerId, PlotId},
    model::{Era, Game},
    rules::Ruleset,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Bound::{Excluded, Unbounded},
    sync::{LazyLock, OnceLock},
};

/// Inputs that can make an automatic condition newly true.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    Historical(Historical),
    Killer(String),
    Victim(String),
    WonderEra(Era),
    Research { civic: bool, key: String },
    Units,
    Buildings,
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
    Parks,
    ThemedBuilding,
    Appeal,
    ForeignAirfield,
}

fn dependencies(condition: &Condition, add: &mut impl FnMut(Source)) {
    use Metric as M;
    use Source as S;
    match condition {
        Condition::AtLeast(metric, _) => add(match metric {
            M::Historical(h) => S::Historical(*h),
            M::Kills(key) => S::Killer((*key).into()),
            M::Victims(key) => S::Victim((*key).into()),
            M::Units(_) | M::ClassUnits(_) | M::LandCombatUnits | M::Corps | M::Armies => S::Units,
            M::Buildings(_) | M::PowerPlants => S::Buildings,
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
            M::GreatPeople | M::GreatPeopleClass(_) => S::GreatPeople,
            M::Artifacts | M::Works => S::ThemedBuilding,
            M::Parks => S::Parks,
            M::GovernmentSlots | M::GovernmentTier | M::Policies => S::Government,
        }),
        Condition::Technology(key) | Condition::Civic(key) => add(S::Research {
            civic: matches!(condition, Condition::Civic(_)),
            key: (*key).into(),
        }),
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
        }
        Condition::BreathtakingNeighborhood => {
            add(S::Districts);
            add(S::Appeal);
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

fn build_dependencies(stock: bool) -> BTreeMap<Source, Vec<catalog::Automatic>> {
    let mut result = BTreeMap::<_, Vec<_>>::new();
    for entry in catalog::publication_conditions(stock) {
        dependencies(entry.condition, &mut |source| {
            result.entry(source).or_default().push(entry)
        });
    }
    result
}

fn dependents(ruleset_id: &str) -> &'static BTreeMap<Source, Vec<catalog::Automatic>> {
    static STOCK: LazyLock<BTreeMap<Source, Vec<catalog::Automatic>>> =
        LazyLock::new(|| build_dependencies(true));
    static AUTHORED: LazyLock<BTreeMap<Source, Vec<catalog::Automatic>>> =
        LazyLock::new(|| build_dependencies(false));
    if ruleset_id == crate::content::STOCK_RULESET_ID {
        &STOCK
    } else {
        &AUTHORED
    }
}

/// Derived data maintained only while an exclusive runner owns all mutations.
#[derive(Clone, Debug, Default)]
pub(crate) struct TrackedInputs {
    needs_full: bool,
    dirty: BTreeMap<PlayerId, BTreeSet<Source>>,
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
    game.systems.research_boosts.tracking = Some(TrackedInputs {
        needs_full: true,
        ..TrackedInputs::default()
    });
}

pub(crate) fn untrack(game: &mut Game) {
    game.systems.research_boosts.tracking = None;
}

pub(crate) fn mark_all(game: &mut Game) {
    if let Some(tracking) = &mut game.systems.research_boosts.tracking {
        tracking.needs_full = true;
    }
}

pub(crate) fn is_full_pass(game: &Game) -> bool {
    game.systems
        .research_boosts
        .tracking
        .as_ref()
        .is_none_or(|tracking| tracking.needs_full)
}

pub(crate) fn begin_full_pass(game: &mut Game) {
    if let Some(tracking) = &mut game.systems.research_boosts.tracking {
        // Complex transitions may have bypassed scoped hooks. An exact check
        // will build the index from current state if it needs it again.
        *tracking = TrackedInputs::default();
    }
}

pub(crate) fn mark(game: &mut Game, actor: PlayerId, source: Source) {
    if let Some(tracking) = &mut game.systems.research_boosts.tracking
        && !tracking.needs_full
        && (matches!(source, Source::Killer(_) | Source::Victim(_))
            || dependents(&game.ruleset_id).contains_key(&source))
    {
        tracking.dirty.entry(actor).or_default().insert(source);
    }
}

/// Reconcile one tile's membership and invalidate Appeal for its local district owners.
pub(crate) fn plot_changed(game: &mut Game, plot: PlotId) {
    let Some(tracking) = &mut game.systems.research_boosts.tracking else {
        return;
    };
    if tracking.needs_full {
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
        if let Some(owner) = game
            .board
            .get(site)
            .and_then(|tile| game.districts.get(tile.district?))
            .and_then(|district| game.cities.get(district.city))
            .map(|city| city.owner)
        {
            mark(game, owner, Source::Appeal);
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
    let mut candidates = BTreeMap::new();
    for source in dirty {
        let source = match source {
            Source::Killer(key) => Source::Killer(evaluate::base(rules, &key).into()),
            Source::Victim(key) => Source::Victim(evaluate::base(rules, &key).into()),
            source => source,
        };
        for entry in dependents(&rules.id).get(&source).into_iter().flatten() {
            if entry.kind.definitions(rules).contains_key(entry.key) {
                candidates.insert((entry.kind.is_civic(), entry.key), *entry);
            }
        }
    }
    let tracking = game
        .systems
        .research_boosts
        .tracking
        .as_ref()
        .expect("tracked pass");
    let eligible = eligible_with_sources(
        rules,
        game,
        actor,
        candidates.into_values(),
        evaluate::PlotSources::Tracked(&tracking.improvements),
    );
    grant_eligible(rules, game, actor, eligible)
}

/// Effects may grant another actor research immediately, before queued dispatch.
pub(crate) fn on_event(game: &mut Game, event: &GameEvent) {
    use Source as S;
    if is_full_pass(game) {
        return;
    }
    match event {
        GameEvent::ResearchCompleted { actor, key, civic } => mark(
            game,
            *actor,
            S::Research {
                civic: *civic,
                key: key.clone(),
            },
        ),
        GameEvent::GreatPersonRecruited { actor, .. } => mark(game, *actor, S::GreatPeople),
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
            Production::Building(_) => {
                mark(game, *actor, S::Buildings);
                mark(game, *actor, S::ThemedBuilding);
            }
            Production::Wonder { plot, .. } => plot_changed(game, *plot),
            // System projects and repairs have multiple possible effects.
            Production::Project(_) | Production::Repair(_) => mark_all(game),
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
    fn tracked_history_uses_only_affected_actors_and_candidates_in_catalog_order() {
        let (mut rules, mut game) = fixture();
        rules.id = "authored".into();
        game.ruleset_id = rules.id.clone();
        let actor = PlayerId(1);
        track(&mut game);
        begin_full_pass(&mut game);
        let before = serde_json::to_string(&game).unwrap();

        let events = [
            Event::Occurred(Historical::CampCleared),
            Event::WonderCompleted { era: Era::Future },
            Event::Occurred(Historical::NaturalWonderDiscovered),
        ];
        let mut full: Game = serde_json::from_str(&before).unwrap();
        assert!(is_full_pass(&full));
        for event in events {
            record(&mut full, actor, event.clone());
            record(&mut game, actor, event);
        }
        assert_eq!(next_dirty_actor(&game, None), Some(actor));
        assert_eq!(next_dirty_actor(&game, Some(actor)), None);
        let actual = apply_dirty(&rules, &mut game, actor);
        let expected = TriggerPass::new(&rules).apply(&mut full, actor);
        assert_eq!(
            actual
                .iter()
                .map(|boost| boost.key.as_str())
                .collect::<Vec<_>>(),
            [
                "astrology",
                "buttress",
                "flight",
                "drama_and_poetry",
                "military_tradition"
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
    fn triggered_improvement_bonuses_use_changed_tile_owner_and_operational_state() {
        let (mut rules, mut game) = fixture();
        rules.id = "authored".into();
        game.ruleset_id = rules.id.clone();
        let actor = PlayerId(1);
        let plots = [PlotId(1), PlotId(15), PlotId(42)];
        for plot in plots {
            game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                kind: "mine".into(),
                pillaged: false,
            });
        }
        track(&mut game);
        begin_full_pass(&mut game);

        for plot in plots {
            crate::lifecycle::set_plot_owner(&mut game, plot, Some(actor));
        }
        let plot = plots[2];
        game.systems.air.fallout.insert(plot, game.turn + 1);
        plot_changed(&mut game, plot);
        assert!(improvement_index(&game).is_none());
        assert_eq!(next_dirty_actor(&game, None), Some(actor));
        assert!(apply_dirty(&rules, &mut game, actor).is_empty());
        assert_eq!(
            improvement_index(&game)
                .unwrap()
                .plots(actor)
                .collect::<Vec<_>>(),
            plots
        );

        crate::lifecycle::set_plot_owner(&mut game, plot, None);
        let replacement = PlotId(43);
        game.board.get_mut(replacement).unwrap().improvement =
            game.board.get(plot).unwrap().improvement.clone();
        crate::lifecycle::set_plot_owner(&mut game, replacement, Some(actor));
        assert_eq!(
            improvement_index(&game)
                .unwrap()
                .plots(actor)
                .collect::<Vec<_>>(),
            [plots[0], plots[1], replacement]
        );
        game.systems.air.fallout.remove(&plot);
        let mut full = game.clone();
        let actual = apply_dirty(&rules, &mut game, actor);
        assert_eq!(actual, TriggerPass::new(&rules).apply(&mut full, actor));
        assert_eq!(
            actual
                .iter()
                .map(|boost| boost.key.as_str())
                .collect::<Vec<_>>(),
            ["apprenticeship", "craftsmanship"]
        );
        assert_eq!(next_dirty_actor(&game, None), None);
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
            kind: "mine".into(),
            pillaged: false,
        });
        let adjustment = 3 - crate::geography::appeal_value(&game, site);
        game.board.get_mut(site).unwrap().appeal += adjustment;
        assert_eq!(crate::geography::appeal_value(&game, site), 3);
        track(&mut game);
        begin_full_pass(&mut game);

        game.board.get_mut(mine).unwrap().improvement = None;
        plot_changed(&mut game, mine);
        assert_eq!(next_dirty_actor(&game, None), Some(owner));
        let mut full = game.clone();
        let actual = apply_dirty(&rules, &mut game, owner);
        assert_eq!(actual, TriggerPass::new(&rules).apply(&mut full, owner));
        assert_eq!(
            actual,
            [Boost {
                key: "conservation".into(),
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
        begin_full_pass(&mut game);
        for actor in [later, earlier] {
            crate::engine::grant_research(&rules, &mut game, actor, "construction", false).unwrap();
            on_event(
                &mut game,
                &GameEvent::ResearchCompleted {
                    actor,
                    key: "construction".into(),
                    civic: false,
                },
            );
        }
        assert_eq!(next_dirty_actor(&game, Some(earlier)), Some(later));
        let actual = apply_dirty(&rules, &mut game, later);
        assert_eq!(
            actual,
            [Boost {
                key: "games_and_recreation".into(),
                civic: true
            }]
        );
        assert_eq!(next_dirty_actor(&game, Some(earlier)), None);
        assert_eq!(next_dirty_actor(&game, None), Some(earlier));
    }
}
