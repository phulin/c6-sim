//! Typed, deterministic research triggers for the approximate Gathering Storm rules.
use crate::model::DistrictKind;
use crate::{
    engine::{GameEvent, ProductionSource},
    ids::PlayerId,
    model::{Game, Player, PlayerKind, Production},
    research::{
        ResearchKind,
        membership::{CivicId, Domains, TechnologyId},
    },
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub players: BTreeMap<PlayerId, History>,
    #[serde(skip)]
    pub(crate) tracking: Option<TrackedInputs>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    pub counters: BTreeMap<Historical, u32>,
    pub kills_by_unit: BTreeMap<String, u32>,
    #[serde(default)]
    pub kills_by_class: Vec<(crate::rules::UnitClass, u32)>,
    #[serde(default)]
    pub victims_by_unit: BTreeMap<String, u32>,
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
        attacker_kind: String,
        attacker_class: crate::rules::UnitClass,
        victim_kind: String,
        victim_class: crate::rules::UnitClass,
        victim_barbarian: bool,
    },
    Occurred(Historical),
    UnitKilled {
        attacker_kind: String,
        victim_barbarian: bool,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Boost {
    pub key: String,
    pub civic: bool,
}

pub fn record(game: &mut Game, actor: PlayerId, event: Event) {
    let tracking = !is_full_pass(game);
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
            let newly_eligible = tracking.then(|| Source::Victim(victim_kind.clone()));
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
            if let Some(source) = newly_eligible {
                mark(game, actor, source);
            }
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
            let newly_eligible = tracking.then(|| Source::Killer(attacker_kind.clone()));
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
            if let Some(source) = newly_eligible {
                mark(game, actor, source);
            }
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
use evaluate::{
    BuildingTargets, Evaluation, ImprovementSources, PlotSources, ReplacementBases, RequiredInput,
};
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

fn research_keys(rules: &Ruleset) -> impl Iterator<Item = (bool, &String)> {
    [(false, &rules.technologies), (true, &rules.civics)]
        .into_iter()
        .flat_map(|(civic, tree)| tree.keys().map(move |key| (civic, key)))
}

/// Every research entry gets a typed condition or an explicit unavailable reason.
pub fn definitions(rules: &Ruleset) -> Vec<Definition> {
    research_keys(rules)
        .map(|(civic, key)| Definition {
            key: key.clone(),
            civic,
            condition: catalog::condition_for_rules(rules, key, civic),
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
    )
}

fn eligible_with_sources(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    automatic: impl Iterator<Item = catalog::Automatic>,
    sources: PlotSources<'_>,
) -> Vec<Boost> {
    let Some(player) = game.players.get(actor) else {
        return vec![];
    };
    let evaluation = evaluate::Evaluation::new(rules, game, actor, player, sources, None);
    matching_boosts(
        &evaluation,
        automatic.filter(|entry| entry.kind.can_receive_boost(player, entry.key)),
    )
}

fn matching_boosts(
    evaluation: &evaluate::Evaluation<'_>,
    automatic: impl Iterator<Item = catalog::Automatic>,
) -> Vec<Boost> {
    automatic
        .filter(|entry| evaluate::matches(evaluation, entry.condition))
        .map(|entry| Boost {
            key: entry.key.into(),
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

    if rules.id != crate::content::STOCK_RULESET_ID {
        return Vec::new();
    }
    let (actor, triggers): (_, &[_]) = match event {
        GameEvent::ProductionCompleted {
            actor,
            item: Production::Building(building),
            source:
                ProductionSource::Production | ProductionSource::Purchase | ProductionSource::Grant,
            ..
        } => {
            let base = evaluate::base(rules, building);
            let key = match base {
                "ancient_walls" => Some("engineering"),
                "armory" => Some("gunpowder"),
                "water_mill" => Some("construction"),
                _ => None,
            };
            let Some(player) = stock_boost_player(game, *actor) else {
                return Vec::new();
            };
            use crate::civilization::{ContentKind, replacement_for};
            let mut boosts = Vec::new();
            if Civic.can_receive_boost(player, "drama_and_poetry")
                && rules.civics.contains_key("drama_and_poetry")
                && evaluate::owns_world_wonder(game, *actor)
            {
                boosts.push(Boost {
                    key: "drama_and_poetry".into(),
                    civic: true,
                });
            }
            // Construction itself satisfies this callback, even in a pillaged district.
            if let Some(key) = key
                && rules.technologies.contains_key(key)
                && replacement_for(rules, player, ContentKind::Building, base) == building.as_str()
            {
                boosts.push(Boost {
                    key: key.into(),
                    civic: false,
                });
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
            if !rules.wonders.contains_key(kind.as_str())
                || stock_boost_player(game, *actor).is_none()
            {
                return Vec::new();
            }
            let era = rules.wonder_unlock_era(kind).unwrap_or_default();
            let boosts = catalog::WONDER_COMPLETION
                .iter()
                .filter_map(|&(kind, key)| catalog::automatic_entry(rules, kind, key))
                .filter(|entry| match entry.condition {
                    Condition::WorldWonder => evaluate::owns_world_wonder(game, *actor),
                    Condition::WonderEraAtLeast(minimum) => era >= *minimum,
                    _ => false,
                })
                .map(|entry| Boost {
                    key: entry.key.into(),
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
        } if key == "construction" => (*actor, &[(Civic, "games_and_recreation")]),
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
    use crate::civilization::{ContentKind, replacement_for};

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
        ) => game.players.get(*actor).is_some_and(|player| {
            replacement_for(rules, player, ContentKind::District, required.as_str())
                == kind.as_str()
        }),
        _ => true,
    }
}

#[derive(Clone, Copy)]
enum TriggerId {
    Technology(TechnologyId),
    Civic(CivicId),
}

/// Automatic triggers for the research catalogs installed in a decision session.
pub(crate) struct IndexedTriggers {
    domains: Domains,
    batches: Vec<TriggerBatch>,
    building_targets: BuildingTargets,
    replacement_bases: OnceLock<ReplacementBases>,
}

/// Conditions in one batch keep their catalog order. Each bit identifies an
/// entry, so a missing input can rule out all of its entries in one operation.
#[derive(Default)]
struct TriggerBatch {
    entries: Vec<IndexedTrigger>,
    ungated: u128,
    history_masks: Vec<u128>,
    input_masks: Vec<(RequiredInput, u128)>,
}

struct IndexedTrigger {
    key: &'static str,
    id: TriggerId,
    condition: IndexedCondition,
}

enum IndexedCondition {
    Technology(Option<TechnologyId>, &'static str),
    Civic(Option<CivicId>, &'static str),
    Buildings(&'static str, u32, u32),
    Other(&'static Condition),
}

impl TriggerBatch {
    fn add(&mut self, trigger: IndexedTrigger, condition: &Condition) {
        let bit = 1 << self.entries.len();
        let input = RequiredInput::for_condition(condition);
        self.entries.push(trigger);
        match input {
            Some(RequiredInput::History(event)) => {
                let index = event as usize;
                if self.history_masks.len() <= index {
                    self.history_masks.resize(index + 1, 0);
                }
                self.history_masks[index] |= bit;
            }
            Some(input) => {
                if let Some((_, mask)) = self.input_masks.iter_mut().find(|(key, _)| *key == input)
                {
                    *mask |= bit;
                } else {
                    self.input_masks.push((input, bit));
                }
            }
            None => self.ungated |= bit,
        }
    }

    fn candidates<'a>(
        &'a self,
        evaluation: &Evaluation<'_>,
    ) -> impl Iterator<Item = &'a IndexedTrigger> + use<'a> {
        let mut input_mask = self.ungated;
        for event in evaluation.recorded_events() {
            if let Some(mask) = self.history_masks.get(event as usize) {
                input_mask |= mask;
            }
        }
        for &(input, mask) in &self.input_masks {
            if evaluation.has_required_input(input) {
                input_mask |= mask;
            }
        }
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
    pub(crate) fn new(rules: &Ruleset, domains: Domains) -> Self {
        let mut batches = Vec::new();
        let mut batch = TriggerBatch::default();
        let mut building_targets = BuildingTargets::default();
        for entry in
            catalog::publication(rules).filter(|entry| entry.key != entry.kind.repeatable_key())
        {
            let id = match entry.kind {
                ResearchKind::Technology => TriggerId::Technology(
                    domains
                        .technologies
                        .id(entry.key)
                        .expect("installed technology trigger"),
                ),
                ResearchKind::Civic => TriggerId::Civic(
                    domains
                        .civics
                        .id(entry.key)
                        .expect("installed civic trigger"),
                ),
            };
            if batch.entries.len() == u128::BITS as usize {
                batches.push(std::mem::take(&mut batch));
            }
            let condition = match entry.condition {
                Condition::Technology(key) => {
                    IndexedCondition::Technology(domains.technologies.id(*key), key)
                }
                Condition::Civic(key) => IndexedCondition::Civic(domains.civics.id(*key), key),
                Condition::AtLeast(Metric::Buildings(key), minimum) => {
                    IndexedCondition::Buildings(key, building_targets.insert(key) as u32, *minimum)
                }
                Condition::All(items) => {
                    building_targets.include_nested(items);
                    IndexedCondition::Other(entry.condition)
                }
                condition => IndexedCondition::Other(condition),
            };
            batch.add(
                IndexedTrigger {
                    key: entry.key,
                    id,
                    condition,
                },
                entry.condition,
            );
        }
        if !batch.entries.is_empty() {
            batches.push(batch);
        }
        Self {
            domains,
            batches,
            building_targets,
            replacement_bases: OnceLock::new(),
        }
    }

    fn eligible(&self, player: &Player, evaluation: &Evaluation<'_>) -> Vec<Boost> {
        let technologies = player.technologies.lookup(&self.domains.technologies);
        let technology_boosts = player.boosted_techs.lookup(&self.domains.technologies);
        let civics = player.civics.lookup(&self.domains.civics);
        let civic_boosts = player.boosted_civics.lookup(&self.domains.civics);
        let mut boosts = Vec::new();
        for batch in &self.batches {
            for trigger in batch.candidates(evaluation) {
                let key = trigger.key;
                let pending = match trigger.id {
                    TriggerId::Technology(id) => {
                        !technologies.contains(id, || key)
                            && !technology_boosts.contains(id, || key)
                    }
                    TriggerId::Civic(id) => {
                        !civics.contains(id, || key) && !civic_boosts.contains(id, || key)
                    }
                };
                if !pending {
                    continue;
                }
                let satisfied = match trigger.condition {
                    IndexedCondition::Technology(Some(id), key) => {
                        technologies.contains(id, || key)
                    }
                    IndexedCondition::Civic(Some(id), key) => civics.contains(id, || key),
                    IndexedCondition::Technology(None, key) => technologies.contains_undefined(key),
                    IndexedCondition::Civic(None, key) => civics.contains_undefined(key),
                    IndexedCondition::Buildings(key, index, minimum) => {
                        minimum == 0
                            || evaluation.operating_building_count(key, Some(index as usize))
                                >= minimum
                    }
                    IndexedCondition::Other(condition) => evaluate::matches(evaluation, condition),
                };
                if satisfied {
                    boosts.push(Boost {
                        key: key.into(),
                        civic: matches!(trigger.id, TriggerId::Civic(_)),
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
                replacement_bases: triggers.replacement_bases.get_or_init(|| {
                    ReplacementBases::new(rules, triggers.building_targets.clone())
                }),
            },
            improvements: ImprovementSources::default(),
        }
    }

    #[inline(always)]
    pub(crate) fn apply(&self, game: &mut Game, actor: PlayerId) -> Vec<Boost> {
        let sources = PlotSources::FullPass(&self.improvements);
        let boosts = match &self.automatic {
            TriggerEntries::Named(entries) => {
                eligible_with_sources(self.rules, game, actor, entries.iter().copied(), sources)
            }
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
                );
                triggers.eligible(player, &evaluation)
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
    if crate::research::grant_boost(rules, game, owner, entry.key, entry.kind)
        .expect("stock event trigger references known research")
    {
        game.flow.pending_research_boosts.push(entry.key.to_owned());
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
            (!rules.units.contains_key(*key)).then_some(*key)
        }
        C::AtLeast(M::Buildings(key), _) => (!rules.buildings.contains_key(*key)).then_some(*key),
        C::AtLeast(M::Districts(key) | M::CompletedDistricts(key), _) => {
            (!rules.districts.contains_key(*key)).then_some(key.as_str())
        }
        C::AtLeast(
            M::Improvements(key)
            | M::ImprovementResources(key)
            | M::UnpillagedImprovements(Some(key)),
            _,
        ) => (!rules.improvements.contains_key(*key)).then_some(*key),
        C::AtLeast(M::ResourceImproved(key), _) => {
            (!rules.resources.contains_key(*key)).then_some(*key)
        }
        C::AtLeast(M::ImprovementOnResource(improvement, resource), _)
        | C::ResourceImprovementEvent {
            improvement,
            resource,
        } => {
            return [
                (!rules.improvements.contains_key(*improvement), *improvement),
                (!rules.resources.contains_key(*resource), *resource),
            ]
            .into_iter()
            .filter(|(missing, _)| *missing)
            .map(|(_, key)| key.to_string())
            .collect();
        }
        C::Technology(key) => (!rules.technologies.contains_key(*key)).then_some(*key),
        C::Civic(key) => (!rules.civics.contains_key(*key)).then_some(*key),
        C::ForeignContinentAirfield => {
            return [
                (
                    !rules.districts.contains_key(DistrictKind::Aerodrome),
                    DistrictKind::Aerodrome.as_str(),
                ),
                (!rules.improvements.contains_key("airstrip"), "airstrip"),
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
    use crate::{
        research::planning::Compiled,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn indexed_full_pass_preserves_installed_triggers_and_grant_order() {
        let mut rules = Ruleset::stock();
        let mut original = new_game(&rules, GameConfig::default()).unwrap();
        let actor = original.active_player;
        rules.technologies.remove("masonry");
        rules
            .technologies
            .insert("a_custom_technology".into(), Default::default());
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
        player.boosted_techs.insert("buttress".into());
        player.civics.insert("drama_and_poetry".into());

        let mut named = original.clone();
        let expected = TriggerPass::new(&rules).apply(&mut named, actor);
        assert_eq!(
            expected
                .iter()
                .map(|boost| boost.key.as_str())
                .collect::<Vec<_>>(),
            ["astrology", "foreign_trade", "military_tradition"]
        );

        let compiled = Compiled::new(&rules, &original);
        let triggers = IndexedTriggers::new(&rules, compiled.domains());
        let mut bound = original.clone();
        compiled.bind_membership(&mut bound);
        let expected_state = serde_json::to_vec(&named).unwrap();
        for mut game in [original, bound] {
            assert_eq!(
                TriggerPass::indexed(&rules, &triggers).apply(&mut game, actor),
                expected
            );
            assert_eq!(serde_json::to_vec(&game).unwrap(), expected_state);
        }
    }

    #[test]
    fn indexed_full_pass_resolves_authored_research_and_unit_replacements() {
        use crate::{
            civilization::{ContentKind, UniqueContent},
            model::Unit,
        };

        let mut rules = Ruleset::stock();
        rules.id = "authored".into();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = game.active_player;
        rules.civics.remove("feudalism");
        for (key, base) in [
            ("custom_galley", "intermediate_galley"),
            ("intermediate_galley", "galley"),
        ] {
            rules.unique_content.insert(
                key.into(),
                UniqueContent {
                    constructible: false,
                    kind: ContentKind::Unit,
                    civilization: None,
                    leader: None,
                    replaces: Some(base.into()),
                },
            );
        }
        let mut units = Vec::new();
        for _ in 0..2 {
            units.push(game.units.insert(Unit {
                owner: actor,
                kind: "custom_galley".into(),
                ..Unit::default()
            }));
        }
        let player = game.players.get_mut(actor).unwrap();
        player.units.extend(units);
        player.technologies.insert("construction".into());
        player.civics.insert("feudalism".into());

        let mut named = game.clone();
        let expected = TriggerPass::new(&rules).apply(&mut named, actor);
        for key in ["shipbuilding", "stirrups", "games_and_recreation"] {
            assert!(expected.iter().any(|boost| boost.key == key), "{key}");
        }
        let compiled = Compiled::new(&rules, &game);
        let triggers = IndexedTriggers::new(&rules, compiled.domains());
        compiled.bind_membership(&mut game);
        assert!(triggers.replacement_bases.get().is_none());
        assert_eq!(
            TriggerPass::indexed(&rules, &triggers).apply(&mut game, actor),
            expected
        );
        assert!(triggers.replacement_bases.get().is_some());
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
        player.civilization = "phoenicia".into();
        player.leader = "dido".into();
        let unit = |kind: &str| Unit {
            owner: actor,
            kind: kind.into(),
            hp: 100,
            ..Unit::default()
        };
        let create =
            |game: &mut Game, kind: &str| crate::lifecycle::create_unit(&rules, game, unit(kind));
        let first_bireme = create(&mut game, "bireme");
        create(&mut game, "galley");
        assert!(
            !ResearchKind::Technology.boosted(game.players.get(actor).unwrap(), "shipbuilding")
        );

        crate::lifecycle::remove_unit_with_delayed_owner_slot(&rules, &mut game, first_bireme);
        let fixture = crate::lifecycle::insert_unit(&mut game, unit("bireme"));
        create(&mut game, "builder");
        assert!(
            !TriggerPass::new(&rules)
                .apply(&mut game, actor)
                .iter()
                .any(|boost| boost.key == "shipbuilding")
        );
        assert!(
            !ResearchKind::Technology.boosted(game.players.get(actor).unwrap(), "shipbuilding")
        );
        crate::lifecycle::remove_unit(&rules, &mut game, fixture);
        create(&mut game, "bireme");
        assert!(ResearchKind::Technology.boosted(game.players.get(actor).unwrap(), "shipbuilding"));
        assert_eq!(game.flow.pending_research_boosts, ["shipbuilding"]);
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
                attacker_kind: "field_cannon".into(),
                victim_barbarian: false,
            },
        );
        assert!(
            !eligible(&rules, &game, actor)
                .iter()
                .any(|boost| boost.key == "scorched_earth")
        );
        for _ in 0..2 {
            assert!(
                !ResearchKind::Civic.boosted(game.players.get(actor).unwrap(), "scorched_earth")
            );
            crate::lifecycle::create_unit(
                &rules,
                &mut game,
                Unit {
                    owner: actor,
                    kind: "field_cannon".into(),
                    hp: 100,
                    ..Unit::default()
                },
            );
        }
        assert!(ResearchKind::Civic.boosted(game.players.get(actor).unwrap(), "scorched_earth"));
        assert_eq!(game.flow.pending_research_boosts, ["scorched_earth"]);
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
                    .any(|boost| boost.key == "cartography")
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
                .any(|boost| boost.key == "cartography")
        );
        assert!(
            apply_completion_triggers(&rules, &mut game, &completed(DistrictKind::Harbor))
                .iter()
                .any(|boost| boost.key == "cartography")
        );
    }
}
