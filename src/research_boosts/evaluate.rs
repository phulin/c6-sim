use super::{Condition, Historical, History, Metric, incremental::ImprovementIndex};
use crate::model::DistrictKind;
use crate::{
    civilization::{ContentKind, replacement_for},
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass, compiled_buildings::BuildingNames},
};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, OnceLock},
};

/// Replacement identity follows actual content regardless of the current owner's civilization.
pub(super) fn base<'a>(rules: &'a Ruleset, key: &'a str) -> &'a str {
    let replacement = |key: &str| {
        rules
            .unique_content
            .get(key)
            .and_then(|d| d.replaces.as_deref())
    };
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
    by_key: HashMap<String, String>,
    targets: BuildingTargets,
    building_groups: OnceLock<Option<BuildingGroups>>,
}

impl ReplacementBases {
    pub(super) fn new(rules: &Ruleset, targets: BuildingTargets) -> Self {
        Self {
            by_key: rules
                .unique_content
                .iter()
                .filter_map(|(key, content)| {
                    content.replaces.as_ref()?;
                    Some((key.clone(), base(rules, key).to_owned()))
                })
                .collect(),
            targets,
            building_groups: OnceLock::new(),
        }
    }

    fn building_groups(&self, rules: &Ruleset, game: &Game) -> Option<&BuildingGroups> {
        self.building_groups
            .get_or_init(|| BuildingGroups::new(rules, game, self))
            .as_ref()
    }
}

const UNIVERSITY: u32 = 1;
const POWER_PLANTS: u32 = 0b1110;

/// Count only the building groups requested by this session's trigger catalog.
#[derive(Clone)]
pub(super) struct BuildingTargets(Vec<&'static str>);

impl Default for BuildingTargets {
    fn default() -> Self {
        Self(vec![
            "university",
            "coal_power_plant",
            "oil_power_plant",
            "nuclear_power_plant",
        ])
    }
}

impl BuildingTargets {
    fn index(&self, key: &str) -> Option<usize> {
        self.0.iter().position(|&target| target == key)
    }

    pub(super) fn insert(&mut self, key: &'static str) -> usize {
        self.index(key).unwrap_or_else(|| {
            self.0.push(key);
            self.0.len() - 1
        })
    }

    pub(super) fn include_nested(&mut self, items: &[Condition]) {
        for item in items {
            match item {
                Condition::AtLeast(Metric::Buildings(key), _) => {
                    self.insert(key);
                }
                Condition::All(items) => self.include_nested(items),
                _ => {}
            }
        }
    }
}

struct BuildingGroups {
    names: Arc<BuildingNames>,
    by_id: Vec<u32>,
}

impl BuildingGroups {
    fn new(rules: &Ruleset, game: &Game, bases: &ReplacementBases) -> Option<Self> {
        let targets = &bases.targets;
        let names = game.systems.building_names.as_ref()?;
        // Named inventories can contain undefined keys. The typed inventory
        // iterator omits them, including authored aliases of tracked targets.
        if targets.0.len() > u32::BITS as usize
            || !names.matches(rules)
            || targets.0.iter().any(|&key| names.resolve(key).is_none())
            || bases.by_key.iter().any(|(key, base)| {
                targets.index(base).is_some() && names.resolve(key.as_str()).is_none()
            })
        {
            return None;
        }
        let by_id = names
            .keys()
            .iter()
            .map(|key| {
                let base = bases
                    .by_key
                    .get(key.as_str())
                    .map_or(key.as_str(), String::as_str);
                targets.index(base).map_or(0, |index| 1 << index)
            })
            .collect();
        Some(Self {
            names: Arc::clone(names),
            by_id,
        })
    }

    fn operating<'a>(&'a self, district: &'a District) -> impl Iterator<Item = u32> + 'a {
        district
            .buildings
            .installed_ids(&self.names)
            .filter(|&(_, status)| status == BuildingStatus::Intact)
            .map(|(id, _)| self.by_id[id.index()])
    }
}

struct ImprovedPlot<'a> {
    kind: &'a str,
    resource: Option<&'a str>,
}

#[derive(Default)]
struct UnpillagedImprovementCounts<'a> {
    by_kind: BTreeMap<&'a str, u32>,
    total: u32,
}

struct OperatingBuildings<'a> {
    tallies: BuildingTallies<'a>,
    power_plant_districts: u32,
    university_plots: Vec<PlotId>,
}

enum BuildingTallies<'a> {
    Named(BTreeMap<&'a str, BuildingDistrictCount>),
    Indexed([u32; u32::BITS as usize]),
}

struct BuildingDistrictCount {
    count: u32,
    last_district: usize,
}

struct OwnedUnit<'a> {
    kind: &'a UnitKind,
    base_kind: &'a str,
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
    History(Historical),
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
                M::Historical(event) => Self::History(*event),
                M::Kills(_) => Self::Kills,
                M::Victims(_) => Self::Victims,
                M::Units(_) | M::ClassUnits(_) | M::LandCombatUnits | M::Corps | M::Armies => {
                    Self::Units(*minimum)
                }
                M::Buildings(_)
                | M::PowerPlants
                | M::Districts(_)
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
            Condition::CompletedSpecialtyDistrict
            | Condition::UniversityByMountain
            | Condition::BreathtakingNeighborhood => Some(Self::DistrictSlots(1)),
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
    government_slots: OnceCell<u32>,
    cities: OnceCell<Vec<(CityId, &'a City)>>,
    district_slots: OnceCell<usize>,
    districts: OnceCell<Vec<&'a District>>,
    buildings: OnceCell<OperatingBuildings<'a>>,
    units: OnceCell<Vec<OwnedUnit<'a>>>,
    improvement_sources: PlotSources<'a>,
    improvements: OnceCell<Vec<ImprovedPlot<'a>>>,
    unpillaged: OnceCell<UnpillagedImprovementCounts<'a>>,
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

    pub(super) fn recorded_events(&self) -> impl Iterator<Item = Historical> + '_ {
        self.history
            .into_iter()
            .flat_map(|history| history.counters.iter())
            .filter_map(|(&event, &count)| (count > 0).then_some(event))
    }

    pub(super) fn has_required_input(&self, input: RequiredInput) -> bool {
        use RequiredInput::*;
        match input {
            History(_) => unreachable!("historical inputs are grouped by recorded event"),
            Kills => self
                .history
                .is_some_and(|history| !history.kills_by_unit.is_empty()),
            Victims => self
                .history
                .is_some_and(|history| !history.victims_by_unit.is_empty()),
            Units(count) => {
                self.player.units.len() >= count as usize
                    || self.rules.id == crate::content::STOCK_RULESET_ID
                        && self.game.units.owner_roster_count(self.actor) >= count as usize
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

    fn base(&self, key: &'a str) -> &'a str {
        match self.replacement_bases {
            Some(bases) => bases.by_key.get(key).map_or(key, String::as_str),
            None => base(self.rules, key),
        }
    }

    fn building_groups(&self) -> Option<&BuildingGroups> {
        self.replacement_bases?
            .building_groups(self.rules, self.game)
    }

    pub(super) fn operating_building_count(&self, key: &str, index: Option<usize>) -> u32 {
        match &self.operating_buildings().tallies {
            BuildingTallies::Named(tallies) => tallies.get(key).map_or(0, |tally| tally.count),
            BuildingTallies::Indexed(tallies) => index
                .or_else(|| self.replacement_bases?.targets.index(key))
                .map_or(0, |index| tallies[index]),
        }
    }

    fn operating_buildings(&self) -> &OperatingBuildings<'a> {
        self.buildings.get_or_init(|| {
            if let Some(groups) = self.building_groups() {
                let mut tallies = [0; u32::BITS as usize];
                let mut power_plant_districts = 0;
                let mut university_plots = Vec::new();
                for district in self.districts() {
                    let present = groups
                        .operating(district)
                        .fold(0, |mask, group| mask | group);
                    power_plant_districts += u32::from(present & POWER_PLANTS != 0);
                    if present & UNIVERSITY != 0 {
                        university_plots.push(district.plot);
                    }
                    // A base building and its replacements set the same bit.
                    let mut remaining = present;
                    while remaining != 0 {
                        tallies[remaining.trailing_zeros() as usize] += 1;
                        remaining &= remaining - 1;
                    }
                }
                return OperatingBuildings {
                    tallies: BuildingTallies::Indexed(tallies),
                    power_plant_districts,
                    university_plots,
                };
            }
            let mut tallies = BTreeMap::new();
            let mut power_plant_districts = 0;
            let mut university_plots = Vec::new();
            for (index, district) in self.districts().iter().enumerate() {
                let mut has_power_plant = false;
                for building in district.buildings.unpillaged() {
                    let kind = self.base(building);
                    let tally = tallies.entry(kind).or_insert(BuildingDistrictCount {
                        count: 0,
                        last_district: usize::MAX,
                    });
                    // A base building and any of its replacements count as one in this district.
                    if tally.last_district == index {
                        continue;
                    }
                    tally.count += 1;
                    tally.last_district = index;
                    match kind {
                        "coal_power_plant" | "oil_power_plant" | "nuclear_power_plant" => {
                            has_power_plant = true;
                        }
                        "university" => university_plots.push(district.plot),
                        _ => {}
                    }
                }
                power_plant_districts += u32::from(has_power_plant);
            }
            OperatingBuildings {
                tallies: BuildingTallies::Named(tallies),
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
        if let Some(buildings) = self.buildings.get() {
            return buildings.university_plots.iter().copied().any(by_mountain);
        }
        // This check can succeed before the rest of the player's buildings need to be read.
        if let Some(groups) = self.building_groups() {
            return self.districts().iter().any(|district| {
                groups.operating(district).any(|group| group == UNIVERSITY)
                    && by_mountain(district.plot)
            });
        }
        self.districts().iter().any(|district| {
            district
                .buildings
                .unpillaged()
                .any(|building| self.base(building) == "university")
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
                    base_kind: self.base(&unit.kind),
                    formation: crate::tactics::formation(self.game, id),
                })
            });
            let unplaced = self
                .game
                .units
                .live_unplaced_units(self.actor)
                .map(|unit| OwnedUnit {
                    kind: &unit.kind,
                    base_kind: self.base(&unit.kind),
                    formation: unit.formation.size(),
                });
            placed.chain(unplaced).collect()
        })
    }

    fn improvements(&self) -> &[ImprovedPlot<'a>] {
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

    fn operating_improvement(&self, plot: PlotId, tile: &'a Plot) -> Option<ImprovedPlot<'a>> {
        let improvement = tile.improvement.as_ref()?;
        if improvement.pillaged
            || tile.owner != Some(self.actor)
            || crate::air::fallout_at(self.game, plot)
            || crate::environment::flood_at(self.game, plot)
        {
            return None;
        }
        Some(ImprovedPlot {
            kind: self.base(&improvement.kind),
            resource: tile.resource.as_deref(),
        })
    }

    fn unpillaged_improvements(&self) -> &UnpillagedImprovementCounts<'a> {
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
                *counts.by_kind.entry(improvement.kind.as_str()).or_default() += 1;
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
                    .filter(|(kind, _)| evaluation.base(kind) == *key)
                    .map(|(_, n)| *n)
                    .sum()
            })
            .unwrap_or(0),
        Kills(key) => history
            .map(|h| {
                h.kills_by_unit
                    .iter()
                    .filter(|(kind, _)| evaluation.base(kind) == *key)
                    .map(|(_, n)| *n)
                    .sum()
            })
            .unwrap_or(0),
        // Stock count rows include delayed owner slots. Digital Democracy uses creation.
        Units(key) if *key != "rock_band" && rules.id == crate::content::STOCK_RULESET_ID => {
            let kind = replacement_for(rules, p, ContentKind::Unit, key);
            game.units
                .owner_roster(actor)
                .filter(|(_, unit)| unit.kind().as_str() == kind)
                .count() as u32
        }
        Units(key) => evaluation
            .units()
            .iter()
            .filter(|unit| unit.base_kind == *key)
            .count() as u32,
        Buildings(key) => evaluation.operating_building_count(key, None),
        Districts(key) => evaluation
            .districts()
            .iter()
            .filter(|d| evaluation.base(d.kind.as_str()) == key.as_str())
            .count() as u32,
        CompletedDistricts(key) => {
            let kind = replacement_for(rules, p, ContentKind::District, key.as_str());
            evaluation
                .owned_districts()
                .filter(|d| d.kind.as_str() == kind && crate::production::district_completed(d))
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
                    && plot.resource.as_deref() == Some(*resource)
                    && plot
                        .improvement
                        .as_ref()
                        .is_some_and(|work| work.kind == *improvement)
            })
            .count() as u32,
        DistrictsTotal => evaluation.districts().len() as u32,
        SpecialtyKinds if rules.id == crate::content::STOCK_RULESET_ID => evaluation
            .owned_districts()
            .filter(|d| crate::production::district_completed(d) && evaluation.is_specialty(d))
            .map(|d| d.kind.as_str())
            .collect::<BTreeSet<_>>()
            .len() as u32,
        SpecialtyKinds => evaluation
            .districts()
            .iter()
            .filter(|d| evaluation.is_specialty(d))
            .map(|d| evaluation.base(d.kind.as_str()))
            .collect::<BTreeSet<_>>()
            .len() as u32,
        ImprovementsTotal => evaluation.improvements().len() as u32,
        LandCombatUnits | Corps | Armies if rules.id == crate::content::STOCK_RULESET_ID => {
            evaluation
                .units()
                .iter()
                .filter(|unit| {
                    rules.units.get_kind(unit.kind).is_some_and(|d| {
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
                .count() as u32
        }
        LandCombatUnits => evaluation
            .units()
            .iter()
            .filter(|unit| {
                rules.units.get_kind(unit.kind).is_some_and(|d| {
                    d.domain == Domain::Land
                        && !matches!(
                            d.class,
                            UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                        )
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
        TradeRoutes => game
            .trade_routes
            .iter()
            .filter(|(_, r)| r.owner == actor)
            .count() as u32,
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
        Corps | Armies => evaluation
            .units()
            .iter()
            .filter(|unit| unit.formation == if matches!(metric, Corps) { 2 } else { 3 })
            .count() as u32,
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
            .filter(|person| {
                person.owner == actor && person.definition().is_some_and(|d| d.class == *class)
            })
            .count() as u32,
        PowerPlants => evaluation.operating_buildings().power_plant_districts,
        GovernmentSlots => *evaluation.government_slots.get_or_init(|| {
            rules.governments.get(p.government.as_str()).map_or(0, |g| {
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
        Parks => game
            .systems
            .culture
            .parks
            .iter()
            .filter(|park| game.cities.get(park.city).is_some_and(|c| c.owner == actor))
            .count() as u32,
        GovernmentTier => match p.government.as_str() {
            "chiefdom" => 0,
            "autocracy" | "oligarchy" | "classical_republic" => 1,
            "monarchy" | "theocracy" | "merchant_republic" => 2,
            "democracy" | "fascism" | "communism" => 3,
            "digital_democracy" | "synthetic_technocracy" | "corporate_libertarianism" => 4,
            _ => 0,
        },
        Policies => p.policies.len() as u32,
        ClassUnits(class) => evaluation
            .units()
            .iter()
            .filter(|unit| {
                rules
                    .units
                    .get_kind(unit.kind)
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
        Condition::Technology(key) => p.technologies.contains(*key),
        Condition::Civic(key) => p.civics.contains(*key),
        Condition::Pantheon => p.pantheon.is_some(),
        Condition::Religion => p.religion.is_some(),
        Condition::Alliance => game.players.iter().any(|(other, _)| {
            other != actor
                && game
                    .diplomacy
                    .relation(actor, other)
                    .is_some_and(|r| r.alliance)
        }),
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
            evaluation.base(d.kind.as_str()) == DistrictKind::Neighborhood.as_str()
                && crate::geography::appeal_value(game, d.plot) >= 4
        }),
        Condition::ThemedBuilding => evaluation.cities().iter().any(|(id, _)| {
            ["art_museum", "archaeological_museum"]
                .iter()
                .any(|b| crate::culture::themed(game, *id, b))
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
        civilization::UniqueContent,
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
            .get_mut("chiefdom")
            .unwrap()
            .wildcard_slots = 5;
        assert_eq!(government_slots(&rules, &game), 7);

        let player = game.players.get_mut(actor).unwrap();
        player.government = "authored_government".into();
        assert_eq!(government_slots(&rules, &game), 0);
        rules.governments.insert(
            "authored_government".into(),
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
        rules.id = "authored".into();
        game.ruleset_id = rules.id.clone();
        for (key, replaces) in [
            ("authored_university", "university"),
            ("installed_university", "authored_university"),
        ] {
            rules.unique_content.insert(
                key.into(),
                UniqueContent {
                    constructible: true,
                    kind: ContentKind::Building,
                    civilization: None,
                    leader: None,
                    replaces: Some(replaces.into()),
                },
            );
            rules
                .buildings
                .insert(key.into(), rules.buildings["university"].clone());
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
            "university",
            "authored_university",
            "installed_university",
            "coal_power_plant",
            "oil_power_plant",
        ] {
            district.buildings.install(building.into());
        }
        district.buildings.set_pillaged("university", true);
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
        damaged.buildings.install("nuclear_power_plant".into());
        damaged.buildings.set_pillaged("nuclear_power_plant", true);
        let damaged = game.districts.insert(damaged);
        game.cities.get_mut(city).unwrap().districts.push(damaged);

        let encoded = serde_json::to_string(&game).unwrap();
        let named: Game = serde_json::from_str(&encoded).unwrap();
        game.bind_building_types(&rules);
        let mut targets = BuildingTargets::default();
        targets.insert("installed_university");
        let bases = ReplacementBases::new(&rules, targets);
        assert!(bases.building_groups(&rules, &game).is_some());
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
            assert!(threshold(Metric::Buildings("university"), 0));
            assert!(evaluation.districts.get().is_none());
            assert!(matches(&evaluation, &Condition::UniversityByMountain));
            assert!(evaluation.buildings.get().is_none());

            assert!(threshold(Metric::Buildings("university"), 1));
            assert!(!threshold(Metric::Buildings("university"), 2));
            assert!(!threshold(Metric::Buildings("installed_university"), 1));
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
        district.buildings.install("authored_school".into());
        let district = game.districts.insert(district);
        game.cities.get_mut(city).unwrap().districts.push(district);

        for (key, replaces) in [
            ("authored_school", "undefined_school"),
            ("undefined_school", "university"),
        ] {
            rules.unique_content.insert(
                key.into(),
                UniqueContent {
                    constructible: true,
                    kind: ContentKind::Unit,
                    civilization: None,
                    leader: None,
                    replaces: Some(replaces.into()),
                },
            );
        }
        rules.buildings.insert(
            "authored_school".into(),
            rules.buildings["university"].clone(),
        );
        rules.buildings.insert(
            "undefined_school".into(),
            rules.buildings["university"].clone(),
        );
        game.bind_building_types(&rules);
        let count = |rules: &Ruleset, game: &Game, bases: &ReplacementBases| {
            let evaluation = Evaluation::new(
                rules,
                game,
                actor,
                game.players.get(actor).unwrap(),
                PlotSources::Board,
                Some(bases),
            );
            let university = bases.targets.index("university");
            evaluation.operating_building_count("university", university)
        };
        let bases = ReplacementBases::new(&rules, BuildingTargets::default());
        assert!(bases.building_groups(&rules, &game).is_some());
        assert_eq!(count(&rules, &game, &bases), 1);

        // An undefined intermediary still supplies a replacement base. An
        // undefined installed alias is also legal in an unbound inventory.
        rules.buildings.remove("undefined_school");
        game.bind_building_types(&rules);
        let bases = ReplacementBases::new(&rules, BuildingTargets::default());
        assert!(bases.building_groups(&rules, &game).is_none());
        assert_eq!(count(&rules, &game, &bases), 1);

        let inventory = &mut game.districts.get_mut(district).unwrap().buildings;
        inventory.set_pillaged("authored_school", true);
        inventory.install("undefined_school".into());
        game.bind_building_types(&rules);
        assert_eq!(count(&rules, &game, &bases), 1);

        // Even the count target itself may be absent from the building catalog.
        rules.buildings.remove("university");
        let inventory = &mut game.districts.get_mut(district).unwrap().buildings;
        inventory.set_pillaged("undefined_school", true);
        inventory.install("university".into());
        game.bind_building_types(&rules);
        let bases = ReplacementBases::new(&rules, BuildingTargets::default());
        assert!(bases.building_groups(&rules, &game).is_none());
        assert_eq!(count(&rules, &game, &bases), 1);
    }
}
