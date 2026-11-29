//! Typed, deterministic research triggers for the approximate Gathering Storm rules.

use crate::civilization::district_for;
use crate::model::BuildingKind;
#[cfg(test)]
use crate::model::CivilizationKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
#[cfg(test)]
use crate::model::LeaderKind;
#[cfg(test)]
use crate::model::PlayerCivilization;
use crate::model::UnitKind;
use crate::research::{
    ResearchKey,
    membership::{CivicId, TechnologyId},
};
use crate::{
    engine::{GameEvent, ProductionSource},
    ids::PlayerId,
    model::{Game, Player, PlayerKind, Production},
    research::ResearchKind,
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub players: BTreeMap<PlayerId, History>,
    #[serde(skip)]
    pub(crate) tracking: Option<TrackedInputs>,
}
impl Clone for State {
    fn clone(&self) -> Self {
        Self {
            players: self.players.clone(),
            // A copied game can be edited outside the exclusive decision session.
            tracking: None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    pub counters: BTreeMap<Historical, u32>,
    pub kills_by_unit: BTreeMap<UnitKind, u32>,
    #[serde(default)]
    pub kills_by_class: Vec<(crate::rules::UnitClass, u32)>,
    #[serde(default)]
    pub victims_by_unit: BTreeMap<UnitKind, u32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Historical {
    GovernmentWithSixPolicies,
    AllianceLevelTwo,
    WarDeclaredWithCasusBelli,
    ClassicalWonderBuilt,
    ModernWonderBuilt,
    AtomicWonderBuilt,
    InformationWonderBuilt,
    BarbarianKills,
    CampCleared,
    NaturalWonderDiscovered,
    ContinentDiscovered,
    CoastalCityFounded,
    ResourceFarmBuilt,
    QuarryBuilt,
    PastureBuilt,
    IronMineBuilt,
    ResourceMineBuilt,
    SeaResourceImproved,
    FortBuilt,
    NiterMineBuilt,
    OilWellBuilt,
    CoalMineBuilt,
    AluminumMineBuilt,
    NationalParkCreated,
    ArtifactExtracted,
    DeclarationOfWarReceived,
    UnitPromoted,
    WonderBuilt,
    AncientWonderBuilt,
    MedievalWonderBuilt,
    RenaissanceWonderBuilt,
    IndustrialWonderBuilt,
    GreatScientistRecruited,
    GreatArtistRecruited,
    GreatMusicianRecruited,
    GreatMerchantRecruited,
    GreatProphetRecruited,
    AircraftUsedInCombat,
    FighterKill,
    KnightKill,
    MusketmanKill,
    PrivateerKill,
    SpearmanKill,
    NuclearDeviceDetonated,
    SatelliteLaunched,
    MoonLanding,
    MarsColony,
    SpySucceeded,
    SpyKilled,
    AllianceFormed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Event {
    WonderCompleted {
        era: crate::model::Era,
    },
    CombatKill {
        attacker_kind: UnitKind,
        attacker_class: crate::rules::UnitClass,
        victim_kind: UnitKind,
        victim_class: crate::rules::UnitClass,
        victim_barbarian: bool,
    },
    Occurred(Historical),
    UnitKilled {
        attacker_kind: UnitKind,
        victim_barbarian: bool,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Boost {
    pub key: ResearchKey,
    pub civic: bool,
}

pub fn record(game: &mut Game, actor: PlayerId, event: Event) {
    let history = game
        .systems
        .research_boosts
        .players
        .entry(actor)
        .or_default();
    match event {
        Event::WonderCompleted { era } => {
            let kind = match era {
                crate::model::Era::Ancient => Historical::AncientWonderBuilt,
                crate::model::Era::Classical => Historical::ClassicalWonderBuilt,
                crate::model::Era::Medieval => Historical::MedievalWonderBuilt,
                crate::model::Era::Renaissance => Historical::RenaissanceWonderBuilt,
                crate::model::Era::Industrial => Historical::IndustrialWonderBuilt,
                crate::model::Era::Modern => Historical::ModernWonderBuilt,
                crate::model::Era::Atomic => Historical::AtomicWonderBuilt,
                _ => Historical::InformationWonderBuilt,
            };
            let count = history.counters.entry(kind).or_default();
            *count = count.saturating_add(1);
            let count = history.counters.entry(Historical::WonderBuilt).or_default();
            *count = count.saturating_add(1);
            mark(game, actor, Source::Historical(kind));
            mark(game, actor, Source::Historical(Historical::WonderBuilt));
            mark(
                game,
                actor,
                Source::WonderEra(era.min(crate::model::Era::Information)),
            );
        }
        Event::CombatKill {
            attacker_kind,
            attacker_class,
            victim_kind,
            victim_class: _,
            victim_barbarian,
        } => {
            let count = history.victims_by_unit.entry(victim_kind).or_default();
            *count = count.saturating_add(1);
            if let Some((_, n)) = history
                .kills_by_class
                .iter_mut()
                .find(|(c, _)| *c == attacker_class)
            {
                *n = n.saturating_add(1);
            } else {
                history.kills_by_class.push((attacker_class, 1));
            }
            mark(game, actor, Source::Victim(victim_kind));
            record(
                game,
                actor,
                Event::UnitKilled {
                    attacker_kind,
                    victim_barbarian,
                },
            );
        }
        Event::Occurred(kind) => {
            let count = history.counters.entry(kind).or_default();
            *count = count.saturating_add(1);
            mark(game, actor, Source::Historical(kind));
            if kind == Historical::AllianceFormed {
                mark(game, actor, Source::Alliance);
            }
            if let Some(era) = wonder_era(kind) {
                mark(game, actor, Source::WonderEra(era));
            }
        }
        Event::UnitKilled {
            attacker_kind,
            victim_barbarian,
        } => {
            let count = history.kills_by_unit.entry(attacker_kind).or_default();
            *count = count.saturating_add(1);
            if victim_barbarian {
                let count = history
                    .counters
                    .entry(Historical::BarbarianKills)
                    .or_default();
                *count = count.saturating_add(1);
                mark(game, actor, Source::Historical(Historical::BarbarianKills));
            }
            mark(game, actor, Source::Killer(attacker_kind));
        }
    }
}
pub mod catalog;
mod city_events;
mod evaluate;
mod improvement_events;
mod incremental;
mod unit_events;
pub use catalog::{Condition, Definition, Metric};
pub(crate) use city_events::{city_created, city_population_changed};
use evaluate::{Evaluation, ImprovementSources, PlotSources, ReplacementBases, RequiredInput};
pub(crate) use improvement_events::{
    improvement_created, improvement_repaired_or_purchased, resource_revealed_under_improvement,
};
pub(crate) use incremental::*;
pub(crate) use unit_events::{formation_changed, unit_registered};

fn wonder_era(history: Historical) -> Option<crate::model::Era> {
    use crate::model::Era;
    Some(match history {
        Historical::AncientWonderBuilt => Era::Ancient,
        Historical::ClassicalWonderBuilt => Era::Classical,
        Historical::MedievalWonderBuilt => Era::Medieval,
        Historical::RenaissanceWonderBuilt => Era::Renaissance,
        Historical::IndustrialWonderBuilt => Era::Industrial,
        Historical::ModernWonderBuilt => Era::Modern,
        Historical::AtomicWonderBuilt => Era::Atomic,
        Historical::InformationWonderBuilt => Era::Information,
        _ => return None,
    })
}

fn research_keys(rules: &Ruleset) -> impl Iterator<Item = (bool, &ResearchKey)> {
    [(false, &rules.technologies), (true, &rules.civics)]
        .into_iter()
        .flat_map(|(civic, tree)| tree.keys().map(move |key| (civic, key)))
}

/// Every research entry gets a typed condition or an explicit unavailable reason.
pub fn definitions(rules: &Ruleset) -> Vec<Definition> {
    research_keys(rules)
        .map(|(civic, key)| Definition {
            key: *key,
            civic,
            condition: catalog::condition(key, civic),
        })
        .collect()
}
/// Evaluate installed conditions against a snapshot. Engine callbacks also require their event.
pub fn eligible(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Boost> {
    eligible_with_sources(
        rules,
        game,
        actor,
        catalog::automatic(rules),
        PlotSources::Board,
        None,
    )
}

fn eligible_with_sources(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    automatic: impl Iterator<Item = catalog::Automatic>,
    sources: PlotSources<'_>,
    standing_counts: Option<&StandingCounts>,
) -> Vec<Boost> {
    let Some(player) = game.players.get(actor) else {
        return vec![];
    };
    let evaluation = evaluate::Evaluation::new(rules, game, actor, player, sources, None)
        .with_standing_counts(standing_counts);
    matching_boosts(
        &evaluation,
        automatic.filter(|entry| entry.kind.can_receive_boost(player, &entry.key)),
    )
}

fn matching_boosts(
    evaluation: &evaluate::Evaluation<'_>,
    automatic: impl Iterator<Item = catalog::Automatic>,
) -> Vec<Boost> {
    automatic
        .filter(|entry| evaluate::matches(evaluation, entry.condition))
        .map(|entry| Boost {
            key: entry.key,
            civic: entry.kind.is_civic(),
        })
        .collect()
}

pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<Boost> {
    let boosts = eligible(rules, game, actor);
    grant_eligible(rules, game, actor, boosts)
}

/// Stock completion callbacks can grant progress before the next city is processed.
pub(crate) fn apply_completion_triggers(
    rules: &Ruleset,
    game: &mut Game,
    event: &GameEvent,
) -> Vec<Boost> {
    use ResearchKind::Civic;

    let (actor, triggers): (_, &[_]) = match event {
        GameEvent::ProductionCompleted {
            actor,
            item: Production::Building(building),
            source:
                ProductionSource::Production | ProductionSource::Purchase | ProductionSource::Grant,
            ..
        } => {
            let base = evaluate::building_base(rules, *building);
            let key = match base {
                BuildingKind::AncientWalls => {
                    Some(ResearchKey::Technology(TechnologyId::Engineering))
                }
                BuildingKind::Armory => Some(ResearchKey::Technology(TechnologyId::Gunpowder)),
                BuildingKind::WaterMill => {
                    Some(ResearchKey::Technology(TechnologyId::Construction))
                }
                _ => None,
            };
            let Some(player) = stock_boost_player(game, *actor) else {
                return Vec::new();
            };
            use crate::civilization::building_for;
            let mut boosts = Vec::new();
            if Civic.can_receive_boost(player, &ResearchKey::Civic(CivicId::DramaAndPoetry))
                && rules
                    .civics
                    .contains_key(&ResearchKey::Civic(CivicId::DramaAndPoetry))
                && evaluate::owns_world_wonder(game, *actor)
            {
                boosts.push(Boost {
                    key: ResearchKey::Civic(CivicId::DramaAndPoetry),
                    civic: true,
                });
            }
            // Construction itself satisfies this callback, even in a pillaged district.
            if let Some(key) = key
                && rules.technologies.contains_key(&key)
                && building_for(rules, player, base) == *building
            {
                boosts.push(Boost { key, civic: false });
            }
            return grant_eligible(rules, game, *actor, boosts);
        }
        GameEvent::ProductionCompleted {
            actor,
            item: Production::District { .. },
            source: ProductionSource::Production | ProductionSource::Purchase,
            ..
        } => (*actor, catalog::DISTRICT_COMPLETION),
        GameEvent::ProductionCompleted {
            actor,
            item: Production::Wonder { kind, .. },
            ..
        } => {
            if !rules.wonders.contains_key(*kind) || stock_boost_player(game, *actor).is_none() {
                return Vec::new();
            }
            let era = rules.wonder_unlock_era(*kind).unwrap_or_default();
            let boosts = catalog::WONDER_COMPLETION
                .iter()
                .filter_map(|&(kind, key)| catalog::automatic_entry(rules, kind, key))
                .filter(|entry| match entry.condition {
                    Condition::WorldWonder => evaluate::owns_world_wonder(game, *actor),
                    Condition::WonderEraAtLeast(minimum) => era >= *minimum,
                    _ => false,
                })
                .map(|entry| Boost {
                    key: entry.key,
                    civic: entry.kind.is_civic(),
                })
                .collect();
            return grant_eligible(rules, game, *actor, boosts);
        }
        GameEvent::GreatPersonRecruited { actor, .. } => (*actor, catalog::UNIT_CREATION),
        GameEvent::ResearchCompleted {
            actor,
            key,
            civic: false,
        } if *key == ResearchKey::Technology(TechnologyId::Construction) => (
            *actor,
            &[(Civic, ResearchKey::Civic(CivicId::GamesAndRecreation))],
        ),
        _ => return Vec::new(),
    };
    if stock_boost_player(game, actor).is_none() {
        return Vec::new();
    }
    let installed = triggers
        .iter()
        .filter_map(|&(kind, key)| catalog::automatic_entry(rules, kind, key));
    let boosts = eligible_with_sources(
        rules,
        game,
        actor,
        installed.filter(|entry| matches_completion_event(rules, game, event, entry.condition)),
        PlotSources::Board,
        None,
    );
    grant_eligible(rules, game, actor, boosts)
}

fn stock_boost_player(game: &Game, actor: PlayerId) -> Option<&Player> {
    game.players
        .get(actor)
        .filter(|player| player.kind != PlayerKind::Barbarian)
}

fn matches_completion_event(
    rules: &Ruleset,
    game: &Game,
    event: &GameEvent,
    condition: &Condition,
) -> bool {
    match (event, condition) {
        (
            GameEvent::GreatPersonRecruited { class, .. },
            Condition::AtLeast(Metric::GreatPeopleClass(required), _),
        ) => class == required,
        (GameEvent::GreatPersonRecruited { .. }, _) => false,
        (
            GameEvent::ProductionCompleted {
                actor,
                item: Production::District { kind, .. },
                ..
            },
            Condition::AtLeast(Metric::CompletedDistricts(required), _),
        ) => game
            .players
            .get(*actor)
            .is_some_and(|player| district_for(rules, player, *required) == *kind),
        _ => true,
    }
}

/// Automatic triggers for the research catalogs installed in a decision session.
pub(crate) struct IndexedTriggers {
    batches: Vec<TriggerBatch>,
    replacement_bases: OnceLock<ReplacementBases>,
}

/// Conditions in one batch keep their catalog order. Each bit identifies an
/// entry, so a missing input can rule out all of its entries in one operation.
#[derive(Default)]
struct TriggerBatch {
    entries: Vec<IndexedTrigger>,
    ungated: u128,
    history_masks: Vec<Vec<(u32, u128)>>,
    history_entries: u128,
    building_masks: Vec<Vec<(u32, u128)>>,
    building_entries: u128,
    research_masks: Vec<(ResearchKey, u128)>,
    input_masks: Vec<(RequiredInput, u128)>,
}

struct IndexedTrigger {
    key: ResearchKey,
    // Exact input masks already proved these entries' conditions.
    remaining: Option<&'static Condition>,
}

impl TriggerBatch {
    fn add(&mut self, entry: catalog::Automatic) {
        let bit = 1 << self.entries.len();
        let remaining = match *entry.condition {
            Condition::AtLeast(Metric::Historical(event), minimum) if minimum > 0 => {
                Self::add_threshold(&mut self.history_masks, event as usize, minimum, bit);
                self.history_entries |= bit;
                None
            }
            Condition::AtLeast(Metric::Buildings(kind), minimum) if minimum > 0 => {
                Self::add_threshold(&mut self.building_masks, kind.index(), minimum, bit);
                self.building_entries |= bit;
                None
            }
            Condition::Technology(id) => {
                Self::add_mask(&mut self.research_masks, id.into(), bit);
                None
            }
            Condition::Civic(id) => {
                Self::add_mask(&mut self.research_masks, id.into(), bit);
                None
            }
            _ => {
                if let Some(input) = RequiredInput::for_condition(entry.condition) {
                    Self::add_mask(&mut self.input_masks, input, bit);
                } else {
                    self.ungated |= bit;
                }
                Some(entry.condition)
            }
        };
        self.entries.push(IndexedTrigger {
            key: entry.key,
            remaining,
        });
    }

    fn add_mask<K: PartialEq>(masks: &mut Vec<(K, u128)>, key: K, bit: u128) {
        if let Some((_, mask)) = masks.iter_mut().find(|(existing, _)| *existing == key) {
            *mask |= bit;
        } else {
            masks.push((key, bit));
        }
    }

    fn add_threshold(masks: &mut Vec<Vec<(u32, u128)>>, index: usize, minimum: u32, bit: u128) {
        if masks.len() <= index {
            masks.resize_with(index + 1, Vec::new);
        }
        masks[index].push((minimum, bit));
    }

    fn reached_thresholds(masks: &[Vec<(u32, u128)>], index: usize, count: u32) -> u128 {
        let mut reached = 0;
        if let Some(thresholds) = masks.get(index) {
            for &(minimum, bit) in thresholds {
                if count >= minimum {
                    reached |= bit;
                }
            }
        }
        reached
    }

    fn candidates<'a>(
        &'a self,
        player: &Player,
        evaluation: &Evaluation<'_>,
        selected: u128,
    ) -> impl Iterator<Item = &'a IndexedTrigger> + use<'a> {
        let mut input_mask = self.ungated;
        if self.history_entries & selected != 0 {
            for (event, count) in evaluation.recorded_events() {
                input_mask |= Self::reached_thresholds(&self.history_masks, event as usize, count);
            }
        }
        if self.building_entries & selected != 0
            && evaluation.has_required_input(RequiredInput::DistrictSlots(1))
        {
            for (index, count) in evaluation.operating_building_counts() {
                input_mask |= Self::reached_thresholds(&self.building_masks, index, count);
            }
        }
        for &(key, mask) in &self.research_masks {
            if mask & selected != 0 && key.kind().completed(player, &key) {
                input_mask |= mask;
            }
        }
        for &(input, mask) in &self.input_masks {
            if mask & selected != 0 && evaluation.has_required_input(input) {
                input_mask |= mask;
            }
        }
        input_mask &= selected;
        std::iter::from_fn(move || {
            if input_mask == 0 {
                return None;
            }
            let index = input_mask.trailing_zeros() as usize;
            input_mask &= input_mask - 1;
            Some(&self.entries[index])
        })
    }
}

impl IndexedTriggers {
    pub(crate) fn new(rules: &Ruleset) -> Self {
        let mut batches = Vec::new();
        let mut batch = TriggerBatch::default();
        for entry in catalog::publication(rules) {
            if batch.entries.len() == u128::BITS as usize {
                batches.push(std::mem::take(&mut batch));
            }
            batch.add(entry);
        }
        if !batch.entries.is_empty() {
            batches.push(batch);
        }
        Self {
            batches,
            replacement_bases: OnceLock::new(),
        }
    }

    fn eligible(
        &self,
        player: &Player,
        evaluation: &Evaluation<'_>,
        selection: Option<TriggerSet>,
    ) -> Vec<Boost> {
        let mut boosts = Vec::new();
        for (index, batch) in self.batches.iter().enumerate() {
            let selected = selection.map_or(u128::MAX, |set| set.batch(index));
            for trigger in batch.candidates(player, evaluation, selected) {
                let key = trigger.key;
                if !key.kind().can_receive_boost(player, &key) {
                    continue;
                }
                if trigger
                    .remaining
                    .is_none_or(|condition| evaluate::matches(evaluation, condition))
                {
                    boosts.push(Boost {
                        key,
                        civic: key.kind().is_civic(),
                    });
                }
            }
        }
        boosts
    }
}

enum TriggerEntries<'a> {
    Named(Vec<catalog::Automatic>),
    Indexed {
        triggers: &'a IndexedTriggers,
        replacement_bases: &'a ReplacementBases,
    },
}

/// Inputs shared across all players during one pass of automatic research triggers.
pub(crate) struct TriggerPass<'a> {
    rules: &'a Ruleset,
    automatic: TriggerEntries<'a>,
    improvements: ImprovementSources,
}

impl<'a> TriggerPass<'a> {
    pub(crate) fn new(rules: &'a Ruleset) -> Self {
        let mut automatic = Vec::with_capacity(rules.technologies.len() + rules.civics.len());
        automatic.extend(catalog::publication(rules));
        Self {
            rules,
            automatic: TriggerEntries::Named(automatic),
            improvements: ImprovementSources::default(),
        }
    }

    pub(crate) fn indexed(rules: &'a Ruleset, triggers: &'a IndexedTriggers) -> Self {
        Self {
            rules,
            automatic: TriggerEntries::Indexed {
                triggers,
                replacement_bases: triggers
                    .replacement_bases
                    .get_or_init(|| ReplacementBases::new(rules)),
            },
            improvements: ImprovementSources::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn apply(&self, game: &mut Game, actor: PlayerId) -> Vec<Boost> {
        self.apply_selected(game, actor, None)
    }

    pub(crate) fn apply_standing(
        &self,
        game: &mut Game,
        actor: PlayerId,
        anchor: bool,
    ) -> Vec<Boost> {
        let selection = take_standing_selection(game, actor, anchor);
        self.apply_selected(game, actor, selection)
    }

    #[inline(always)]
    fn apply_selected(
        &self,
        game: &mut Game,
        actor: PlayerId,
        selection: Option<TriggerSet>,
    ) -> Vec<Boost> {
        let counts = selection.and_then(|_| standing_counts(game));
        let sources = PlotSources::FullPass(&self.improvements);
        let boosts = match &self.automatic {
            TriggerEntries::Named(entries) => eligible_with_sources(
                self.rules,
                game,
                actor,
                entries
                    .iter()
                    .copied()
                    .enumerate()
                    .filter_map(|(index, entry)| {
                        let selected = selection.is_none_or(|set| set.contains(index));
                        selected.then_some(entry)
                    }),
                sources,
                counts,
            ),
            TriggerEntries::Indexed {
                triggers,
                replacement_bases,
            } => {
                let Some(player) = game.players.get(actor) else {
                    return Vec::new();
                };
                let evaluation = Evaluation::new(
                    self.rules,
                    game,
                    actor,
                    player,
                    sources,
                    Some(replacement_bases),
                )
                .with_standing_counts(counts);
                triggers.eligible(player, &evaluation, selection)
            }
        };
        grant_eligible(self.rules, game, actor, boosts)
    }
}

fn grant_eligible(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    boosts: Vec<Boost>,
) -> Vec<Boost> {
    boosts
        .into_iter()
        .filter(|boost| {
            crate::research::grant_boost(
                rules,
                game,
                actor,
                &boost.key,
                crate::research::ResearchKind::from_civic(boost.civic),
            )
            .expect("eligible boost references known research")
        })
        .collect()
}

fn grant_callback(rules: &Ruleset, game: &mut Game, owner: PlayerId, entry: catalog::Automatic) {
    if crate::research::grant_boost(rules, game, owner, &entry.key, entry.kind)
        .expect("stock event trigger references known research")
    {
        game.flow.pending_research_boosts.push(entry.key);
    }
}

/// Named authoritative inputs needed by a condition. Historical inputs cannot be
/// reconstructed from an endpoint snapshot after the triggering objects vanish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputRequirement {
    Event(Historical),
    KillHistory,
    VictimHistory,
    Units,
    Buildings,
    Wonders,
    Districts,
    Improvements,
    ResourceImprovementEvent,
    Cities,
    Contacts,
    TradeRoutes,
    Religion,
    Government,
    GreatPeople,
    Culture,
    Research,
    Geography,
    Unsupported(&'static str),
    ExternalReward(&'static str),
}
pub fn input_requirements(condition: &Condition) -> Vec<InputRequirement> {
    use InputRequirement as I;
    use Metric as M;
    let mut result = match condition {
        Condition::AtLeast(metric, _) => vec![match metric {
            M::Historical(h) => I::Event(*h),
            M::Kills(_) => I::KillHistory,
            M::Victims(_) => I::VictimHistory,
            M::Units(_) | M::ClassUnits(_) | M::LandCombatUnits | M::Corps | M::Armies => I::Units,
            M::Buildings(_) | M::PowerPlants => I::Buildings,
            M::Districts(_) | M::CompletedDistricts(_) | M::SpecialtyKinds | M::DistrictsTotal => {
                I::Districts
            }
            M::Improvements(_)
            | M::ImprovementsTotal
            | M::UnpillagedImprovements(_)
            | M::ImprovementResources(_)
            | M::ImprovementOnResource(_, _)
            | M::ResourceImproved(_) => I::Improvements,
            M::CityPopulation | M::MaximumPopulation => I::Cities,
            M::MetMajors | M::MetCityStates => I::Contacts,
            M::TradeRoutes | M::ForeignTradeRoutes => I::TradeRoutes,
            M::ReligionCities => I::Religion,
            M::GreatPeople | M::GreatPeopleClass(_) => I::GreatPeople,
            M::Artifacts | M::Works | M::Parks => I::Culture,
            M::GovernmentSlots | M::GovernmentTier | M::Policies => I::Government,
        }],
        Condition::Technology(_) | Condition::Civic(_) => vec![I::Research],
        Condition::Pantheon | Condition::Religion => vec![I::Religion],
        Condition::Alliance => vec![I::Contacts],
        Condition::WorldWonder => vec![I::Wonders],
        Condition::WonderEraAtLeast(_) => vec![I::Event(Historical::WonderBuilt)],
        Condition::CompletedSpecialtyDistrict => vec![I::Districts],
        Condition::UniversityByMountain => vec![I::Buildings, I::Districts],
        Condition::BreathtakingNeighborhood => vec![I::Districts, I::Geography],
        Condition::ForeignContinentAirfield => {
            vec![I::Cities, I::Districts, I::Improvements, I::Geography]
        }
        Condition::ResourceImprovementEvent { .. } => vec![I::ResourceImprovementEvent],
        Condition::ThemedBuilding => vec![I::Culture],
        Condition::All(items) => items.iter().flat_map(input_requirements).collect(),
        Condition::ExternalOnly(reason) => vec![I::ExternalReward(reason)],
        Condition::Unavailable(reason) => vec![I::Unsupported(reason)],
    };
    result.dedup();
    result
}

/// Missing stable IDs are reported explicitly for custom/partial rulesets.
pub fn missing_references(rules: &Ruleset, condition: &Condition) -> Vec<String> {
    use Condition as C;
    use Metric as M;
    let absent = match condition {
        C::AtLeast(M::Units(key) | M::Kills(key) | M::Victims(key), _) => {
            (!rules.units.contains_key(*key)).then_some(key.as_str())
        }
        C::AtLeast(M::Buildings(key), _) => {
            (!rules.buildings.contains_key(*key)).then_some(key.as_str())
        }
        C::AtLeast(M::Districts(key) | M::CompletedDistricts(key), _) => {
            (!rules.districts.contains_key(*key)).then_some(key.as_str())
        }
        C::AtLeast(
            M::Improvements(key)
            | M::ImprovementResources(key)
            | M::UnpillagedImprovements(Some(key)),
            _,
        ) => (!rules.improvements.contains_key(*key)).then_some(key.as_str()),
        C::AtLeast(M::ResourceImproved(key), _) => {
            (!rules.resources.contains_key(*key)).then_some(key.as_str())
        }
        C::AtLeast(M::ImprovementOnResource(improvement, resource), _)
        | C::ResourceImprovementEvent {
            improvement,
            resource,
        } => {
            return [
                (
                    !rules.improvements.contains_key(*improvement),
                    improvement.as_str(),
                ),
                (!rules.resources.contains_key(*resource), resource.as_str()),
            ]
            .into_iter()
            .filter(|(missing, _)| *missing)
            .map(|(_, key)| key.to_string())
            .collect();
        }
        C::Technology(key) => {
            (!rules.technologies.contains_key(&(*key).into())).then_some(key.as_str())
        }
        C::Civic(key) => (!rules.civics.contains_key(&(*key).into())).then_some(key.as_str()),
        C::ForeignContinentAirfield => {
            return [
                (
                    !rules.districts.contains_key(DistrictKind::Aerodrome),
                    DistrictKind::Aerodrome.as_str(),
                ),
                (
                    !rules.improvements.contains_key(ImprovementKind::Airstrip),
                    ImprovementKind::Airstrip.as_str(),
                ),
            ]
            .into_iter()
            .filter(|(missing, _)| *missing)
            .map(|(_, key)| key.to_string())
            .collect();
        }
        C::All(items) => {
            return items
                .iter()
                .flat_map(|c| missing_references(rules, c))
                .collect();
        }
        _ => None,
    };
    absent.into_iter().map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::{GameConfig, new_game};

    #[test]
    fn indexed_candidates_use_building_and_history_thresholds_and_research_prerequisites() {
        use crate::model::{City, District};

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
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
        let first = game.districts.insert(district.clone());
        district.buildings.set_pillaged(BuildingKind::Market, true);
        let second = game.districts.insert(district);
        game.cities
            .get_mut(city)
            .unwrap()
            .districts
            .extend([first, second]);
        for _ in 0..2 {
            record(
                &mut game,
                actor,
                Event::Occurred(Historical::BarbarianKills),
            );
        }

        let keys = [
            TechnologyId::BronzeWorking.into(),
            TechnologyId::Stirrups.into(),
            CivicId::Guilds.into(),
        ];
        let triggers = IndexedTriggers::new(&rules);
        let candidates = |game: &Game| {
            let player = game.players.get(actor).unwrap();
            let evaluation = Evaluation::new(&rules, game, actor, player, PlotSources::Board, None);
            triggers
                .batches
                .iter()
                .flat_map(|batch| batch.candidates(player, &evaluation, u128::MAX))
                .map(|trigger| trigger.key)
                .collect::<Vec<_>>()
        };
        let before = candidates(&game);
        assert!(keys.iter().all(|key| !before.contains(key)));

        game.districts
            .get_mut(second)
            .unwrap()
            .buildings
            .set_pillaged(BuildingKind::Market, false);
        record(
            &mut game,
            actor,
            Event::Occurred(Historical::BarbarianKills),
        );
        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert(CivicId::Feudalism);
        let restored: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        for mut game in [game, restored] {
            let after = candidates(&game);
            assert_eq!(
                after
                    .into_iter()
                    .filter(|key| keys.contains(key))
                    .collect::<Vec<_>>(),
                keys
            );
            let mut named = game.clone();
            assert_eq!(
                TriggerPass::indexed(&rules, &triggers).apply(&mut game, actor),
                TriggerPass::new(&rules).apply(&mut named, actor)
            );
            assert_eq!(
                serde_json::to_vec(&game).unwrap(),
                serde_json::to_vec(&named).unwrap()
            );
        }
    }

    #[test]
    fn indexed_full_pass_preserves_installed_triggers_and_grant_order() {
        let mut rules = Ruleset::stock();
        let mut original = new_game(&rules, GameConfig::default()).unwrap();
        let actor = original.active_player;
        rules.technologies.remove(&TechnologyId::Masonry.into());
        rules.technologies.insert(
            TechnologyId::Mining.into(),
            crate::rules::ResearchDef::default(),
        );
        for event in [
            Event::Occurred(Historical::CampCleared),
            Event::Occurred(Historical::ContinentDiscovered),
            Event::Occurred(Historical::NaturalWonderDiscovered),
            Event::Occurred(Historical::QuarryBuilt),
            Event::Occurred(Historical::ResourceFarmBuilt),
            Event::WonderCompleted {
                era: crate::model::Era::Classical,
            },
        ] {
            record(&mut original, actor, event);
        }
        let player = original.players.get_mut(actor).unwrap();
        player.boosted_techs.insert(TechnologyId::Buttress);
        player.civics.insert(CivicId::DramaAndPoetry);

        let mut named = original.clone();
        let expected = TriggerPass::new(&rules).apply(&mut named, actor);
        assert_eq!(
            expected.iter().map(|boost| boost.key).collect::<Vec<_>>(),
            [
                ResearchKey::Technology(TechnologyId::Astrology),
                ResearchKey::Civic(CivicId::ForeignTrade),
                ResearchKey::Civic(CivicId::MilitaryTradition)
            ]
        );

        let triggers = IndexedTriggers::new(&rules);
        let restored = serde_json::from_slice(&serde_json::to_vec(&original).unwrap()).unwrap();
        let expected_state = serde_json::to_vec(&named).unwrap();
        for mut game in [original, restored] {
            assert_eq!(
                TriggerPass::indexed(&rules, &triggers).apply(&mut game, actor),
                expected
            );
            assert_eq!(serde_json::to_vec(&game).unwrap(), expected_state);
        }
    }

    #[test]
    fn indexed_full_pass_uses_the_same_inputs_as_the_named_stock_pass() {
        use crate::{
            civilization::{ContentKind, UniqueContent},
            model::Unit,
        };

        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        rules.civics.remove(&CivicId::Feudalism.into());
        for (key, base) in [
            (UnitKind::GreatGeneral, UnitKind::GreatAdmiral),
            (UnitKind::GreatAdmiral, UnitKind::Galley),
        ] {
            rules.unique_content.items.insert(
                key,
                UniqueContent {
                    constructible: false,
                    kind: ContentKind::Unit,
                    civilization: None,
                    leader: None,
                    replaces: Some(base),
                },
            );
        }
        let mut units = Vec::new();
        for _ in 0..2 {
            units.push(game.units.insert(Unit {
                owner: actor,
                kind: UnitKind::GreatGeneral,
                ..Unit::default()
            }));
        }
        let player = game.players.get_mut(actor).unwrap();
        player.units.extend(units);
        player.technologies.insert(TechnologyId::Construction);
        player.civics.insert(CivicId::Feudalism);

        let mut named = game.clone();
        let expected = TriggerPass::new(&rules).apply(&mut named, actor);
        assert!(
            !expected
                .iter()
                .any(|boost| boost.key == ResearchKey::Technology(TechnologyId::Shipbuilding))
        );
        for key in [
            ResearchKey::Technology(TechnologyId::Stirrups),
            ResearchKey::Civic(CivicId::GamesAndRecreation),
        ] {
            assert!(expected.iter().any(|boost| boost.key == key), "{key}");
        }
        let triggers = IndexedTriggers::new(&rules);
        assert!(triggers.replacement_bases.get().is_none());
        assert_eq!(
            TriggerPass::indexed(&rules, &triggers).apply(&mut game, actor),
            expected
        );
        assert_eq!(
            serde_json::to_vec(&game).unwrap(),
            serde_json::to_vec(&named).unwrap()
        );
    }

    #[test]
    fn stock_unit_creation_requires_the_trigger_type_and_the_owners_exact_roster() {
        use crate::model::Unit;

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        let player = game.players.get_mut(actor).unwrap();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Phoenicia));
        player.leader = Some(LeaderKind::Dido);
        let unit = |kind: UnitKind| Unit {
            owner: actor,
            kind: kind.into(),
            hp: 100,
            ..Unit::default()
        };
        let create = |game: &mut Game, kind: UnitKind| {
            crate::lifecycle::create_unit(&rules, game, unit(kind))
        };
        let first_bireme = create(&mut game, UnitKind::Bireme);
        create(&mut game, UnitKind::Galley);
        assert!(!ResearchKind::Technology.boosted(
            game.players.get(actor).unwrap(),
            &ResearchKey::Technology(TechnologyId::Shipbuilding)
        ));

        crate::lifecycle::remove_unit_with_delayed_owner_slot(&rules, &mut game, first_bireme);
        let fixture = crate::lifecycle::insert_unit(&mut game, unit(UnitKind::Bireme));
        create(&mut game, UnitKind::Builder);
        assert!(
            !TriggerPass::new(&rules)
                .apply(&mut game, actor)
                .iter()
                .any(|boost| boost.key == ResearchKey::Technology(TechnologyId::Shipbuilding))
        );
        assert!(!ResearchKind::Technology.boosted(
            game.players.get(actor).unwrap(),
            &ResearchKey::Technology(TechnologyId::Shipbuilding)
        ));
        crate::lifecycle::remove_unit(&rules, &mut game, fixture);
        create(&mut game, UnitKind::Bireme);
        assert!(ResearchKind::Technology.boosted(
            game.players.get(actor).unwrap(),
            &ResearchKey::Technology(TechnologyId::Shipbuilding)
        ));
        assert_eq!(
            game.flow.pending_research_boosts,
            [ResearchKey::Technology(TechnologyId::Shipbuilding)]
        );
    }

    #[test]
    fn stock_scorched_earth_counts_field_cannons_instead_of_kills() {
        use crate::model::Unit;

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        record(
            &mut game,
            actor,
            Event::UnitKilled {
                attacker_kind: UnitKind::FieldCannon,
                victim_barbarian: false,
            },
        );
        assert!(
            !eligible(&rules, &game, actor)
                .iter()
                .any(|boost| boost.key == ResearchKey::Civic(CivicId::ScorchedEarth))
        );
        for _ in 0..2 {
            assert!(!ResearchKind::Civic.boosted(
                game.players.get(actor).unwrap(),
                &ResearchKey::Civic(CivicId::ScorchedEarth)
            ));
            crate::lifecycle::create_unit(
                &rules,
                &mut game,
                Unit {
                    owner: actor,
                    kind: UnitKind::FieldCannon,
                    hp: 100,
                    ..Unit::default()
                },
            );
        }
        assert!(ResearchKind::Civic.boosted(
            game.players.get(actor).unwrap(),
            &ResearchKey::Civic(CivicId::ScorchedEarth)
        ));
        assert_eq!(
            game.flow.pending_research_boosts,
            [ResearchKey::Civic(CivicId::ScorchedEarth)]
        );
    }

    #[test]
    fn stock_cartography_counts_completed_harbors_even_when_pillaged() {
        use crate::{
            ids::PlotId,
            model::{City, District},
            production::ConstructionStatus,
        };

        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        for (index, construction) in [ConstructionStatus::Complete, ConstructionStatus::Placed]
            .into_iter()
            .enumerate()
        {
            let city = game.cities.insert(City {
                owner: actor,
                ..Default::default()
            });
            game.players.get_mut(actor).unwrap().cities.push(city);
            let harbor = game.districts.insert(District {
                city,
                kind: DistrictKind::Harbor,
                plot: PlotId(index as u32),
                pillaged: index == 0,
                construction,
                ..Default::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(harbor);
            assert!(
                !eligible(&rules, &game, actor)
                    .iter()
                    .any(|boost| boost.key == ResearchKey::Technology(TechnologyId::Cartography))
            );
            if index == 1 {
                game.districts.get_mut(harbor).unwrap().construction = ConstructionStatus::Complete;
            }
        }
        let city = game.players.get(actor).unwrap().cities[1];
        let completed = |kind: DistrictKind| GameEvent::ProductionCompleted {
            actor,
            city,
            item: Production::District {
                kind,
                plot: PlotId(1),
                layout: Default::default(),
            },
            source: ProductionSource::Production,
            plaza_legacy_resolved: false,
        };
        assert!(
            !apply_completion_triggers(&rules, &mut game, &completed(DistrictKind::Campus))
                .iter()
                .any(|boost| boost.key == ResearchKey::Technology(TechnologyId::Cartography))
        );
        assert!(
            apply_completion_triggers(&rules, &mut game, &completed(DistrictKind::Harbor))
                .iter()
                .any(|boost| boost.key == ResearchKey::Technology(TechnologyId::Cartography))
        );
    }
}
