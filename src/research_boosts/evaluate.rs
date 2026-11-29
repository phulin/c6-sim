use super::{
    Condition, Historical, History, Metric,
    incremental::{ImprovementIndex, StandingCounts, building_families},
};
use crate::civilization::district_for;
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::GovernmentKind;
use crate::model::ImprovementKind;
use crate::model::bookkeeping::OperatingBuildingDistricts;
use crate::{
    civilization::{ContentKind, replacement_for},
    ids::*,
    model::*,
    rules::{Domain, Ruleset},
};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

/// Replacement identity follows actual content regardless of the current owner's civilization.
pub(super) fn base(rules: &Ruleset, key: UnitKind) -> UnitKind {
    let replacement = |key: UnitKind| rules.unique_content.items.get(key).and_then(|d| d.replaces);
    let Some(first) = replacement(key) else {
        return key;
    };
    let mut seen = BTreeSet::from([key]);
    let mut key = first;
    while seen.insert(key) {
        let Some(next) = replacement(key) else {
            break;
        };
        key = next;
    }
    key
}

pub(super) fn owns_world_wonder(game: &Game, actor: PlayerId) -> bool {
    game.world.wonders.values().any(|&city| {
        game.cities
            .get(city)
            .is_some_and(|city| city.owner == actor)
    })
}
/// Precompute replacement chains once for the installed trigger catalog.
pub(super) struct ReplacementBases {
    by_key: crate::rules::stock_kinds::KindMap<UnitKind, UnitKind>,
    building_bases: [BuildingKind; BuildingKind::ALL.len()],
}

impl ReplacementBases {
    pub(super) fn new(rules: &Ruleset) -> Self {
        Self {
            by_key: rules
                .unique_content
                .items
                .iter()
                .filter_map(|(key, content)| {
                    content.replaces.as_ref()?;
                    Some((key, base(rules, key)))
                })
                .collect(),
            building_bases: std::array::from_fn(|index| {
                building_base(rules, BuildingKind::ALL[index])
            }),
        }
    }
}

/// Research counters track replacement identities even in standalone fixtures
/// whose intermediate or target definition is absent from the ruleset.
pub(super) fn building_base(rules: &Ruleset, kind: BuildingKind) -> BuildingKind {
    let replacements = &rules.unique_content.buildings;
    let mut current = kind;
    let mut seen = [false; BuildingKind::ALL.len()];
    while !std::mem::replace(&mut seen[current.index()], true) {
        let Some(next) = replacements.get(current).and_then(|u| u.replaces) else {
            break;
        };
        current = next;
    }
    current
}

pub(super) const POWER_PLANT_KINDS: [BuildingKind; 3] = [
    BuildingKind::CoalPowerPlant,
    BuildingKind::OilPowerPlant,
    BuildingKind::NuclearPowerPlant,
];

#[derive(Debug)]
pub(super) struct BuildingFamilies {
    by_base: [Vec<BuildingKind>; BuildingKind::ALL.len()],
    power_plants: Vec<BuildingKind>,
}

impl BuildingFamilies {
    pub(super) fn new(rules: &Ruleset) -> Self {
        let mut families = Self {
            by_base: std::array::from_fn(|_| Vec::new()),
            power_plants: Vec::new(),
        };
        for &kind in BuildingKind::ALL {
            let base = building_base(rules, kind);
            families.by_base[base.index()].push(kind);
            if POWER_PLANT_KINDS.contains(&base) {
                families.power_plants.push(kind);
            }
        }
        families
    }

    pub(super) fn aliases(&self) -> impl Iterator<Item = (BuildingKind, BuildingKind)> + '_ {
        self.by_base.iter().enumerate().flat_map(|(base, kinds)| {
            kinds
                .iter()
                .map(move |&kind| (kind, BuildingKind::ALL[base]))
        })
    }
}

struct ImprovedPlot {
    kind: ImprovementKind,
    resource: Option<ResourceKind>,
}

#[derive(Default)]
struct UnpillagedImprovementCounts {
    by_kind: crate::rules::stock_kinds::KindMap<ImprovementKind, u32>,
    total: u32,
}

struct OperatingBuildings {
    tallies: [u32; BuildingKind::ALL.len()],
    power_plant_districts: u32,
    university_plots: Vec<PlotId>,
}

struct OwnedUnit<'a> {
    kind: &'a UnitKind,
    base_kind: UnitKind,
    formation: u8,
}

/// Board candidates gathered on first use and shared within one ResearchTriggers pass.
#[derive(Default)]
pub(crate) struct ImprovementSources {
    owned: OnceCell<BTreeMap<PlayerId, Vec<PlotId>>>,
}

pub(super) enum PlotSources<'a> {
    Board,
    FullPass(&'a ImprovementSources),
    Tracked(&'a OnceLock<ImprovementIndex>),
}

/// Cheap necessary inputs shared by several installed triggers. Reaching the
/// bound only makes a condition a candidate for authoritative evaluation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RequiredInput {
    Kills,
    Victims,
    Units(u32),
    Cities,
    DistrictSlots(u32),
    Contacts(u32),
    TradeRoutes(u32),
    GreatPeople(u32),
    Religion,
    Pantheon,
    Parks(u32),
    ThemedWorkCount,
}

impl RequiredInput {
    pub(super) fn for_condition(condition: &Condition) -> Option<Self> {
        use Metric as M;
        match condition {
            Condition::AtLeast(_, 0) => None,
            Condition::AtLeast(metric, minimum) => Some(match metric {
                M::Kills(_) => Self::Kills,
                M::Victims(_) => Self::Victims,
                M::Units(_) | M::ClassUnits(_) | M::LandCombatUnits | M::Corps | M::Armies => {
                    Self::Units(*minimum)
                }
                M::Historical(_) => return None,
                M::Buildings(_) | M::PowerPlants => return None,
                M::Districts(_)
                | M::CompletedDistricts(_)
                | M::SpecialtyKinds
                | M::DistrictsTotal => Self::DistrictSlots(*minimum),
                M::CityPopulation | M::MaximumPopulation => Self::Cities,
                M::MetMajors | M::MetCityStates => Self::Contacts(*minimum),
                M::TradeRoutes | M::ForeignTradeRoutes => Self::TradeRoutes(*minimum),
                M::GreatPeople | M::GreatPeopleClass(_) => Self::GreatPeople(*minimum),
                M::ReligionCities => Self::Religion,
                M::Parks => Self::Parks(*minimum),
                _ => return None,
            }),
            Condition::CompletedSpecialtyDistrict | Condition::BreathtakingNeighborhood => {
                Some(Self::DistrictSlots(1))
            }
            Condition::ThemedBuilding => Some(Self::ThemedWorkCount),
            Condition::Religion => Some(Self::Religion),
            Condition::Pantheon => Some(Self::Pantheon),
            Condition::All(conditions) => conditions.iter().find_map(Self::for_condition),
            _ => None,
        }
    }
}

impl ImprovementSources {
    fn owned_plots(&self, game: &Game, actor: PlayerId) -> &[PlotId] {
        self.owned
            .get_or_init(|| {
                let mut owned = BTreeMap::<_, Vec<_>>::new();
                for (index, tile) in game.board.plots.iter().enumerate() {
                    if let Some(owner) = tile.owner
                        && tile.improvement.is_some()
                    {
                        owned.entry(owner).or_default().push(PlotId(index as u32));
                    }
                }
                owned
            })
            .get(&actor)
            .map_or(&[], Vec::as_slice)
    }
}

/// Derived inputs shared by one player's eligibility checks against an immutable game.
/// Conditions that only need history, contacts, or research skip entity and plot scans.
pub(super) struct Evaluation<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    history: Option<&'a History>,
    replacement_bases: Option<&'a ReplacementBases>,
    standing_counts: Option<&'a StandingCounts>,
    building_inputs: Option<(&'a OperatingBuildingDistricts, &'a BuildingFamilies)>,
    government_slots: OnceCell<u32>,
    cities: OnceCell<Vec<(CityId, &'a City)>>,
    district_slots: OnceCell<usize>,
    districts: OnceCell<Vec<&'a District>>,
    buildings: OnceCell<OperatingBuildings>,
    units: OnceCell<Vec<OwnedUnit<'a>>>,
    improvement_sources: PlotSources<'a>,
    improvements: OnceCell<Vec<ImprovedPlot>>,
    unpillaged: OnceCell<UnpillagedImprovementCounts>,
}

impl<'a> Evaluation<'a> {
    pub(super) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        improvement_sources: PlotSources<'a>,
        replacement_bases: Option<&'a ReplacementBases>,
    ) -> Self {
        Self {
            rules,
            game,
            actor,
            player,
            history: game.systems.research_boosts.players.get(&actor),
            replacement_bases,
            standing_counts: None,
            building_inputs: None,
            government_slots: OnceCell::new(),
            cities: OnceCell::new(),
            district_slots: OnceCell::new(),
            districts: OnceCell::new(),
            buildings: OnceCell::new(),
            units: OnceCell::new(),
            improvement_sources,
            improvements: OnceCell::new(),
            unpillaged: OnceCell::new(),
        }
    }

    pub(super) fn with_standing_counts(mut self, counts: Option<&'a StandingCounts>) -> Self {
        self.standing_counts = counts;
        if counts.is_some() {
            self.building_inputs = self
                .game
                .operating_building_districts()
                .zip(building_families(self.game));
        }
        self
    }

    pub(super) fn recorded_events(&self) -> impl Iterator<Item = (Historical, u32)> + '_ {
        self.history
            .into_iter()
            .flat_map(|history| history.counters.iter())
            .map(|(&event, &count)| (event, count))
    }

    pub(super) fn has_required_input(&self, input: RequiredInput) -> bool {
        use RequiredInput::*;
        match input {
            Kills => self
                .history
                .is_some_and(|history| !history.kills_by_unit.is_empty()),
            Victims => self
                .history
                .is_some_and(|history| !history.victims_by_unit.is_empty()),
            Units(count) => {
                self.player.units.len() >= count as usize
                    || self.game.units.owner_roster_count(self.actor) >= count as usize
            }
            Cities => !self.player.cities.is_empty(),
            DistrictSlots(count) => {
                *self.district_slots.get_or_init(|| {
                    self.cities()
                        .iter()
                        .map(|(_, city)| city.districts.len())
                        .sum()
                }) >= count as usize
            }
            Contacts(count) => self.player.met.len() >= count as usize,
            TradeRoutes(count) => self.game.trade_routes.len() >= count as usize,
            GreatPeople(count) => self.game.systems.culture.people.len() >= count as usize,
            Religion => self.player.religion.is_some(),
            Pantheon => self.player.pantheon.is_some(),
            Parks(count) => self.game.systems.culture.parks.len() >= count as usize,
            ThemedWorkCount => self.game.systems.culture.works.len() >= 2,
        }
    }

    fn district_base(&self, kind: DistrictKind) -> DistrictKind {
        crate::civilization::infrastructure::district_root(self.rules, kind).unwrap_or(kind)
    }

    fn base(&self, key: UnitKind) -> UnitKind {
        match self.replacement_bases {
            Some(bases) => bases.by_key.get(key).copied().unwrap_or(key),
            None => base(self.rules, key),
        }
    }

    fn building_base(&self, kind: BuildingKind) -> BuildingKind {
        self.replacement_bases.map_or_else(
            || building_base(self.rules, kind),
            |bases| bases.building_bases[kind.index()],
        )
    }

    pub(super) fn operating_building_count(&self, kind: BuildingKind) -> u32 {
        if let Some((buildings, families)) = self.building_inputs {
            return buildings.count(self.actor, &families.by_base[kind.index()]);
        }
        self.operating_buildings().tallies[kind.index()]
    }

    fn power_plant_district_count(&self) -> u32 {
        if let Some((buildings, families)) = self.building_inputs {
            return buildings.count(self.actor, &families.power_plants);
        }
        self.operating_buildings().power_plant_districts
    }

    fn operating_buildings(&self) -> &OperatingBuildings {
        self.buildings.get_or_init(|| {
            let mut tallies = [0; BuildingKind::ALL.len()];
            let mut last_district = [usize::MAX; BuildingKind::ALL.len()];
            let mut power_plant_districts = 0;
            let mut university_plots = Vec::new();
            for (index, district) in self.districts().iter().enumerate() {
                let mut has_power_plant = false;
                for building in district.buildings.unpillaged() {
                    let kind = self.building_base(building);
                    if last_district[kind.index()] == index {
                        continue;
                    }
                    last_district[kind.index()] = index;
                    tallies[kind.index()] += 1;
                    match kind {
                        BuildingKind::CoalPowerPlant
                        | BuildingKind::OilPowerPlant
                        | BuildingKind::NuclearPowerPlant => {
                            has_power_plant = true;
                        }
                        BuildingKind::University => university_plots.push(district.plot),
                        _ => {}
                    }
                }
                power_plant_districts += u32::from(has_power_plant);
            }
            OperatingBuildings {
                tallies,
                power_plant_districts,
                university_plots,
            }
        })
    }

    fn university_by_mountain(&self) -> bool {
        let by_mountain = |plot| {
            self.game.board.neighbors(plot).iter().any(|neighbor| {
                self.game
                    .board
                    .get(*neighbor)
                    .is_some_and(|tile| tile.terrain == Terrain::Mountain)
            })
        };
        if let Some((buildings, families)) = self.building_inputs {
            return buildings
                .districts(
                    self.actor,
                    &families.by_base[BuildingKind::University.index()],
                )
                .filter_map(|id| self.game.districts.get(id))
                .any(|district| by_mountain(district.plot));
        }
        if let Some(buildings) = self.buildings.get() {
            return buildings.university_plots.iter().copied().any(by_mountain);
        }
        // This check can succeed before the rest of the player's buildings need to be read.
        self.districts().iter().any(|district| {
            district
                .buildings
                .unpillaged()
                .any(|building| self.building_base(building) == BuildingKind::University)
                && by_mountain(district.plot)
        })
    }

    fn cities(&self) -> &[(CityId, &'a City)] {
        self.cities.get_or_init(|| {
            self.player
                .cities
                .iter()
                .filter_map(|&id| {
                    self.game
                        .cities
                        .get(id)
                        .filter(|city| city.owner == self.actor)
                        .map(|city| (id, city))
                })
                .collect()
        })
    }

    fn districts(&self) -> &[&'a District] {
        self.districts.get_or_init(|| {
            self.owned_districts()
                .filter(|district| crate::production::district_operational(district))
                .collect()
        })
    }

    fn owned_districts(&self) -> impl Iterator<Item = &'a District> + '_ {
        self.cities().iter().flat_map(move |&(city_id, city)| {
            city.districts.iter().filter_map(move |&id| {
                self.game
                    .districts
                    .get(id)
                    .filter(|district| district.city == city_id)
            })
        })
    }

    fn is_specialty(&self, district: &District) -> bool {
        self.rules
            .districts
            .get(district.kind)
            .is_some_and(|definition| definition.specialty)
    }

    fn units(&self) -> &[OwnedUnit<'a>] {
        self.units.get_or_init(|| {
            let placed = self.player.units.iter().filter_map(|&id| {
                let unit = self.game.units.get(id).filter(|u| u.owner == self.actor)?;
                Some(OwnedUnit {
                    kind: &unit.kind,
                    base_kind: self.base(unit.kind),
                    formation: crate::tactics::formation(self.game, id),
                })
            });
            let unplaced = self
                .game
                .units
                .live_unplaced_units(self.actor)
                .map(|unit| OwnedUnit {
                    kind: &unit.kind,
                    base_kind: self.base(unit.kind),
                    formation: unit.formation.size(),
                });
            placed.chain(unplaced).collect()
        })
    }

    fn improvements(&self) -> &[ImprovedPlot] {
        self.improvements.get_or_init(|| {
            let owned = match self.improvement_sources {
                PlotSources::Board => {
                    return self
                        .game
                        .board
                        .plots
                        .iter()
                        .enumerate()
                        .filter_map(|(index, tile)| {
                            self.operating_improvement(PlotId(index as u32), tile)
                        })
                        .collect();
                }
                PlotSources::Tracked(index) => {
                    return index
                        .get_or_init(|| ImprovementIndex::new(self.game))
                        .plots(self.actor)
                        .filter_map(|plot| {
                            self.operating_improvement(plot, self.game.board.get(plot)?)
                        })
                        .collect();
                }
                PlotSources::FullPass(sources) => sources.owned_plots(self.game, self.actor),
            };
            // A boost quest can award an Envoy and claim a neutral tile for the
            // City-State's capital before its turn in this pass. ResearchCompleted
            // events run after the pass, so these claims are the only new owned sources.
            let capital = self
                .player
                .capital
                .filter(|_| self.player.kind == PlayerKind::CityState)
                .and_then(|id| self.game.cities.get(id))
                .filter(|city| city.owner == self.actor);
            let capital_claims = capital
                .into_iter()
                .flat_map(|city| &city.territory)
                .filter(|plot| owned.binary_search(plot).is_err());
            owned
                .iter()
                .chain(capital_claims)
                .filter_map(|&plot| self.operating_improvement(plot, self.game.board.get(plot)?))
                .collect()
        })
    }

    fn operating_improvement(&self, plot: PlotId, tile: &'a Plot) -> Option<ImprovedPlot> {
        let improvement = tile.improvement.as_ref()?;
        if improvement.pillaged
            || tile.owner != Some(self.actor)
            || crate::air::fallout_at(self.game, plot)
            || crate::environment::flood_at(self.game, plot)
        {
            return None;
        }
        Some(ImprovedPlot {
            kind: self.rules.improvement_base(improvement.kind),
            resource: tile.resource,
        })
    }

    fn unpillaged_improvements(&self) -> &UnpillagedImprovementCounts {
        self.unpillaged.get_or_init(|| {
            let mut counts = UnpillagedImprovementCounts::default();
            for tile in &self.game.board.plots {
                let Some(improvement) = tile
                    .improvement
                    .as_ref()
                    .filter(|work| !work.pillaged && tile.owner == Some(self.actor))
                else {
                    continue;
                };
                *counts.by_kind.get_or_insert_with(improvement.kind, || 0) += 1;
                // Barbarian Outposts are separate from plot improvements in Game.
                if tile.district.is_none() && tile.city.is_none() {
                    counts.total += 1;
                }
            }
            counts
        })
    }
}

fn count(evaluation: &Evaluation<'_>, metric: &Metric) -> u32 {
    let Evaluation {
        rules,
        game,
        actor,
        player: p,
        history,
        ..
    } = *evaluation;
    use Metric::*;
    match metric {
        Historical(h) => history
            .and_then(|s| s.counters.get(h))
            .copied()
            .unwrap_or(0),
        Victims(key) => history
            .map(|h| {
                h.victims_by_unit
                    .iter()
                    .filter(|(kind, _)| evaluation.base(**kind) == *key)
                    .map(|(_, n)| *n)
                    .sum()
            })
            .unwrap_or(0),
        Kills(key) => history
            .map(|h| {
                h.kills_by_unit
                    .iter()
                    .filter(|(kind, _)| evaluation.base(**kind) == *key)
                    .map(|(_, n)| *n)
                    .sum()
            })
            .unwrap_or(0),
        // Stock count rows include delayed owner slots. Digital Democracy uses creation.
        Units(key) if *key != UnitKind::RockBand => {
            let kind = replacement_for(rules, p, ContentKind::Unit, *key);
            game.units.owner_unit_kind_count(actor, kind)
        }
        Units(key) => evaluation
            .units()
            .iter()
            .filter(|unit| unit.base_kind == *key)
            .count() as u32,
        Buildings(key) => evaluation.operating_building_count(*key),
        Districts(key) => evaluation
            .districts()
            .iter()
            .filter(|d| evaluation.district_base(d.kind) == *key)
            .count() as u32,
        CompletedDistricts(key) => {
            let kind = district_for(rules, p, *key);
            evaluation
                .owned_districts()
                .filter(|d| d.kind == kind && crate::production::district_completed(d))
                .count() as u32
        }
        Improvements(key) => evaluation
            .improvements()
            .iter()
            .filter(|plot| plot.kind == *key)
            .count() as u32,
        ImprovementResources(key) => evaluation
            .improvements()
            .iter()
            .filter(|plot| plot.kind == *key && plot.resource.is_some())
            .count() as u32,
        UnpillagedImprovements(kind) => {
            let counts = evaluation.unpillaged_improvements();
            kind.map_or(counts.total, |kind| {
                counts.by_kind.get(kind).copied().unwrap_or_default()
            })
        }
        ResourceImproved(key) => evaluation
            .improvements()
            .iter()
            .filter(|plot| plot.resource == Some(*key))
            .count() as u32,
        ImprovementOnResource(improvement, resource) => game
            .board
            .plots
            .iter()
            .filter(|plot| {
                plot.owner == Some(actor)
                    && plot.resource == Some(*resource)
                    && plot
                        .improvement
                        .as_ref()
                        .is_some_and(|work| work.kind == *improvement)
            })
            .count() as u32,
        DistrictsTotal => evaluation.districts().len() as u32,
        SpecialtyKinds => evaluation
            .owned_districts()
            .filter(|d| crate::production::district_completed(d) && evaluation.is_specialty(d))
            .map(|d| d.kind)
            .collect::<BTreeSet<_>>()
            .len() as u32,

        ImprovementsTotal => evaluation.improvements().len() as u32,
        LandCombatUnits | Corps | Armies => evaluation
            .units()
            .iter()
            .filter(|unit| {
                rules.units.get(*unit.kind).is_some_and(|d| {
                    (d.melee > 0 || d.ranged > 0 || d.bombard > 0)
                        && match metric {
                            LandCombatUnits => d.domain == Domain::Land,
                            Corps => d.domain == Domain::Land && unit.formation == 2,
                            Armies => {
                                matches!(d.domain, Domain::Land | Domain::Sea)
                                    && unit.formation == 3
                            }
                            _ => unreachable!(),
                        }
                })
            })
            .count() as u32,

        CityPopulation => evaluation.cities().iter().map(|(_, c)| c.population).sum(),
        MaximumPopulation => evaluation
            .cities()
            .iter()
            .map(|(_, c)| c.population)
            .max()
            .unwrap_or(0),
        MetMajors | MetCityStates => p
            .met
            .iter()
            .filter(|id| {
                game.players.get(**id).is_some_and(|q| {
                    q.kind
                        == if matches!(metric, MetMajors) {
                            PlayerKind::Major
                        } else {
                            PlayerKind::CityState
                        }
                })
            })
            .count() as u32,
        TradeRoutes => evaluation.standing_counts.map_or_else(
            || {
                game.trade_routes
                    .iter()
                    .filter(|(_, route)| route.owner == actor)
                    .count() as u32
            },
            |counts| counts.routes(actor),
        ),
        ForeignTradeRoutes => game
            .trade_routes
            .iter()
            .filter(|(_, r)| {
                r.owner == actor
                    && game
                        .cities
                        .get(r.destination)
                        .is_some_and(|c| c.owner != actor)
            })
            .count() as u32,
        ReligionCities => p
            .religion
            .map(|religion| {
                game.cities
                    .iter()
                    .filter(|(_, c)| {
                        c.religion_followers
                            .get(&religion)
                            .is_some_and(|n| *n > c.population / 2)
                    })
                    .count() as u32
            })
            .unwrap_or(0),

        GreatPeople => game
            .systems
            .culture
            .people
            .iter()
            .filter(|person| person.owner == actor)
            .count() as u32,
        GreatPeopleClass(class) => game
            .systems
            .culture
            .people
            .iter()
            .filter(|person| person.owner == actor && person.definition().class == *class)
            .count() as u32,
        PowerPlants => evaluation.power_plant_district_count(),
        GovernmentSlots => *evaluation.government_slots.get_or_init(|| {
            p.government
                .and_then(|kind| rules.governments.get(kind))
                .map_or(0, |g| {
                    g.military_slots + g.economic_slots + g.diplomatic_slots + g.wildcard_slots
                })
        }),
        Artifacts => game
            .systems
            .culture
            .works
            .iter()
            .enumerate()
            .filter(|(id, w)| {
                !game.systems.culture.destroyed_works.contains(&(*id as u32))
                    && w.location.owner(game) == Some(actor)
                    && w.kind == crate::culture::WorkKind::Artifact
            })
            .count() as u32,
        Works => game
            .systems
            .culture
            .works
            .iter()
            .enumerate()
            .filter(|(id, w)| {
                !game.systems.culture.destroyed_works.contains(&(*id as u32))
                    && w.location.owner(game) == Some(actor)
            })
            .count() as u32,
        Parks => evaluation.standing_counts.map_or_else(
            || {
                game.systems
                    .culture
                    .parks
                    .iter()
                    .filter(|park| {
                        game.cities
                            .get(park.city)
                            .is_some_and(|city| city.owner == actor)
                    })
                    .count() as u32
            },
            |counts| counts.parks(actor),
        ),
        GovernmentTier => match p.government {
            Some(GovernmentKind::Chiefdom) => 0,
            Some(
                GovernmentKind::Autocracy
                | GovernmentKind::Oligarchy
                | GovernmentKind::ClassicalRepublic,
            ) => 1,
            Some(
                GovernmentKind::Monarchy
                | GovernmentKind::Theocracy
                | GovernmentKind::MerchantRepublic,
            ) => 2,
            Some(
                GovernmentKind::Democracy | GovernmentKind::Fascism | GovernmentKind::Communism,
            ) => 3,
            Some(
                GovernmentKind::DigitalDemocracy
                | GovernmentKind::SyntheticTechnocracy
                | GovernmentKind::CorporateLibertarianism,
            ) => 4,
            None => 0,
        },
        Policies => p.policies.len() as u32,
        ClassUnits(class) => evaluation
            .units()
            .iter()
            .filter(|unit| {
                rules
                    .units
                    .get(*unit.kind)
                    .is_some_and(|d| d.class == *class)
            })
            .count() as u32,
    }
}
pub(super) fn matches(evaluation: &Evaluation<'_>, condition: &Condition) -> bool {
    let Evaluation {
        game,
        actor,
        player: p,
        history,
        ..
    } = *evaluation;
    match condition {
        Condition::AtLeast(metric, n) => *n == 0 || count(evaluation, metric) >= *n,
        Condition::Technology(key) => p.technologies.contains(key),
        Condition::Civic(key) => p.civics.contains(key),
        Condition::Pantheon => p.pantheon.is_some(),
        Condition::Religion => p.religion.is_some(),
        Condition::Alliance => evaluation.standing_counts.map_or_else(
            || {
                game.players.iter().any(|(other, _)| {
                    other != actor
                        && game
                            .diplomacy
                            .relation(actor, other)
                            .is_some_and(|r| r.alliance)
                })
            },
            |counts| counts.allied(actor),
        ),
        Condition::WorldWonder => owns_world_wonder(game, actor),
        Condition::WonderEraAtLeast(era) => history.is_some_and(|h| {
            h.counters.iter().any(|(kind, n)| {
                *n > 0
                    && match kind {
                        Historical::AncientWonderBuilt => *era <= Era::Ancient,
                        Historical::ClassicalWonderBuilt => *era <= Era::Classical,
                        Historical::MedievalWonderBuilt => *era <= Era::Medieval,
                        Historical::RenaissanceWonderBuilt => *era <= Era::Renaissance,
                        Historical::IndustrialWonderBuilt => *era <= Era::Industrial,
                        Historical::ModernWonderBuilt => *era <= Era::Modern,
                        Historical::AtomicWonderBuilt => *era <= Era::Atomic,
                        Historical::InformationWonderBuilt => *era <= Era::Information,
                        _ => false,
                    }
            })
        }),
        Condition::CompletedSpecialtyDistrict => evaluation
            .owned_districts()
            .any(|d| crate::production::district_completed(d) && evaluation.is_specialty(d)),
        Condition::UniversityByMountain => evaluation.university_by_mountain(),
        Condition::ForeignContinentAirfield => game
            .systems
            .geography
            .foreign_airfields_built
            .contains(&actor),
        Condition::BreathtakingNeighborhood => evaluation.districts().iter().any(|d| {
            evaluation.district_base(d.kind) == DistrictKind::Neighborhood
                && crate::geography::appeal_value(game, d.plot) >= 4
        }),
        Condition::ThemedBuilding => evaluation.cities().iter().any(|(id, _)| {
            [BuildingKind::ArtMuseum, BuildingKind::ArchaeologicalMuseum]
                .into_iter()
                .any(|kind| crate::culture::themed(game, *id, kind.into()))
        }),
        Condition::All(items) => items.iter().all(|c| matches(evaluation, c)),
        Condition::ResourceImprovementEvent { .. }
        | Condition::ExternalOnly(_)
        | Condition::Unavailable(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        content::stock_ruleset,
        production::ConstructionStatus,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn government_slot_thresholds_use_installed_definitions() {
        let mut rules = stock_ruleset();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = PlayerId(0);
        let government_slots = |rules: &Ruleset, game: &Game| {
            let evaluation = Evaluation::new(
                rules,
                game,
                actor,
                game.players.get(actor).unwrap(),
                PlotSources::Board,
                None,
            );
            assert!(matches(
                &evaluation,
                &Condition::AtLeast(Metric::GovernmentSlots, 0)
            ));
            assert!(evaluation.government_slots.get().is_none());
            let count = count(&evaluation, &Metric::GovernmentSlots);
            assert_eq!(evaluation.government_slots.get(), Some(&count));
            for minimum in [6, 8, 10] {
                assert_eq!(
                    matches(
                        &evaluation,
                        &Condition::AtLeast(Metric::GovernmentSlots, minimum)
                    ),
                    count >= minimum,
                );
            }
            count
        };

        assert_eq!(government_slots(&rules, &game), 2);
        rules
            .governments
            .get_mut(GovernmentKind::Chiefdom)
            .unwrap()
            .wildcard_slots = 5;
        assert_eq!(government_slots(&rules, &game), 7);

        let player = game.players.get_mut(actor).unwrap();
        let missing = GovernmentKind::Autocracy;
        rules.governments.remove(missing);
        player.government = Some(missing);
        assert_eq!(government_slots(&rules, &game), 0);
        rules.governments.insert(
            missing,
            crate::rules::GovernmentDef {
                military_slots: 1,
                economic_slots: 2,
                diplomatic_slots: 3,
                wildcard_slots: 4,
                ..Default::default()
            },
        );
        let restored = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        assert_eq!(government_slots(&rules, &restored), 10);
    }

    #[test]
    fn operating_buildings_count_districts_and_share_university_candidates() {
        let mut rules = stock_ruleset();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        for (key, replaces) in [
            (BuildingKind::Madrasa, BuildingKind::University),
            (BuildingKind::NavigationSchool, BuildingKind::Madrasa),
        ] {
            rules.unique_content.buildings.insert(
                key.into(),
                crate::civilization::UniqueBuilding {
                    constructible: true,
                    civilization: None,
                    leader: None,
                    replaces: Some(replaces.into()),
                },
            );
            rules.buildings.insert(
                key.into(),
                rules.buildings[BuildingKind::University].clone(),
            );
        }

        let actor = PlayerId(0);
        let city = game.cities.insert(City {
            owner: actor,
            ..City::default()
        });
        game.players.get_mut(actor).unwrap().cities.push(city);
        let mountain = game.board.neighbors(PlotId(0))[0];
        game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
        let mut district = District {
            city,
            ..District::default()
        };
        for building in [
            BuildingKind::University,
            BuildingKind::Madrasa,
            BuildingKind::NavigationSchool,
            BuildingKind::CoalPowerPlant,
            BuildingKind::OilPowerPlant,
        ] {
            district.buildings.install(building.into());
        }
        district
            .buildings
            .set_pillaged(BuildingKind::University, true);
        let districts = [
            (ConstructionStatus::Complete, false),
            (ConstructionStatus::Placed, false),
            (ConstructionStatus::Complete, true),
        ]
        .map(|(construction, pillaged)| {
            game.districts.insert(District {
                construction,
                pillaged,
                ..district.clone()
            })
        });
        game.cities
            .get_mut(city)
            .unwrap()
            .districts
            .extend(districts);

        let mut damaged = District {
            city,
            ..District::default()
        };
        damaged.buildings.install(BuildingKind::NuclearPowerPlant);
        damaged
            .buildings
            .set_pillaged(BuildingKind::NuclearPowerPlant, true);
        let damaged = game.districts.insert(damaged);
        game.cities.get_mut(city).unwrap().districts.push(damaged);

        let encoded = serde_json::to_string(&game).unwrap();
        let named: Game = serde_json::from_str(&encoded).unwrap();
        let bases = ReplacementBases::new(&rules);
        for (game, bases) in [
            (&named, None),
            (&named, Some(&bases)),
            (&game, Some(&bases)),
        ] {
            let evaluation = Evaluation::new(
                &rules,
                game,
                actor,
                game.players.get(actor).unwrap(),
                PlotSources::Board,
                bases,
            );
            let threshold =
                |metric, amount| matches(&evaluation, &Condition::AtLeast(metric, amount));
            assert!(threshold(Metric::Buildings(BuildingKind::University), 0));
            assert!(evaluation.districts.get().is_none());
            assert!(matches(&evaluation, &Condition::UniversityByMountain));
            assert!(evaluation.buildings.get().is_none());

            assert!(threshold(Metric::Buildings(BuildingKind::University), 1));
            assert!(!threshold(Metric::Buildings(BuildingKind::University), 2));
            assert!(!threshold(
                Metric::Buildings(BuildingKind::NavigationSchool),
                1
            ));
            assert!(threshold(Metric::PowerPlants, 1));
            assert!(!threshold(Metric::PowerPlants, 2));
            assert!(matches(&evaluation, &Condition::UniversityByMountain));
        }
    }

    #[test]
    fn building_groups_follow_research_replacements_in_authored_rules() {
        let mut rules = stock_ruleset();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let actor = PlayerId(0);
        let city = game.cities.insert(City {
            owner: actor,
            ..City::default()
        });
        game.players.get_mut(actor).unwrap().cities.push(city);
        let mut district = District {
            city,
            ..District::default()
        };
        district.buildings.install(BuildingKind::Madrasa);
        let district = game.districts.insert(district);
        game.cities.get_mut(city).unwrap().districts.push(district);

        for (key, replaces) in [
            (BuildingKind::Madrasa, BuildingKind::NavigationSchool),
            (BuildingKind::NavigationSchool, BuildingKind::University),
        ] {
            rules.unique_content.buildings.insert(
                key.into(),
                crate::civilization::UniqueBuilding {
                    constructible: true,
                    civilization: None,
                    leader: None,
                    replaces: Some(replaces.into()),
                },
            );
        }
        rules.buildings.insert(
            BuildingKind::Madrasa,
            rules.buildings[BuildingKind::University].clone(),
        );
        rules.buildings.insert(
            BuildingKind::NavigationSchool,
            rules.buildings[BuildingKind::University].clone(),
        );
        let count = |rules: &Ruleset, game: &Game, bases: &ReplacementBases| {
            let evaluation = Evaluation::new(
                rules,
                game,
                actor,
                game.players.get(actor).unwrap(),
                PlotSources::Board,
                Some(bases),
            );
            evaluation.operating_building_count(BuildingKind::University)
        };
        let bases = ReplacementBases::new(&rules);
        assert_eq!(count(&rules, &game, &bases), 1);

        // An undefined intermediary still supplies a replacement base. An
        // undefined stock identity is also representable in a standalone inventory.
        rules.buildings.remove(BuildingKind::NavigationSchool);
        let bases = ReplacementBases::new(&rules);
        assert_eq!(count(&rules, &game, &bases), 1);

        let inventory = &mut game.districts.get_mut(district).unwrap().buildings;
        inventory.set_pillaged(BuildingKind::Madrasa, true);
        inventory.install(BuildingKind::NavigationSchool);
        assert_eq!(count(&rules, &game, &bases), 1);

        // Even the count target itself may be absent from the building catalog.
        rules.buildings.remove(BuildingKind::University);
        let inventory = &mut game.districts.get_mut(district).unwrap().buildings;
        inventory.set_pillaged(BuildingKind::NavigationSchool, true);
        inventory.install(BuildingKind::University);
        let bases = ReplacementBases::new(&rules);
        assert_eq!(count(&rules, &game, &bases), 1);
    }
}
