//! Home collections for ordinary GS-style museums; exceptional loss is simulator policy.
use super::*;
use crate::content::STOCK_RULESET_ID;

const MUSEUM: &str = "archaeological_museum";
const MUSEUM_SLOT_COUNT: u8 = 3;

const MAX_CATALOG_ERA: Era = Era::Industrial;
const CATALOG_VARIANT_COUNT: u8 = 5;

/// The type of historical activity that supplied the artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
#[serde(try_from = "u8", into = "u8")]
pub enum ArtifactType {
    TribalVillage = 1,
    BarbarianOutpost = 2,
    LandBattle = 3,
    NavalBattle = 4,
}

impl From<ArtifactType> for u8 {
    fn from(value: ArtifactType) -> Self {
        value as Self
    }
}

impl TryFrom<u8> for ArtifactType {
    type Error = &'static str;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::TribalVillage),
            2 => Ok(Self::BarbarianOutpost),
            3 => Ok(Self::LandBattle),
            4 => Ok(Self::NavalBattle),
            _ => Err("unknown artifact type"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactOrigin {
    pub civilization: PlayerId,
    pub era: Era,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactProvenance {
    pub artifact_type: ArtifactType,
    pub actor: ArtifactOrigin,
    pub target: Option<ArtifactOrigin>,
}

impl ArtifactProvenance {
    pub(super) fn catalog_era(self) -> Era {
        self.actor
            .era
            .min(self.target.map_or(MAX_CATALOG_ERA, |target| target.era))
            .min(MAX_CATALOG_ERA)
    }

    fn origins(self) -> impl Iterator<Item = ArtifactOrigin> {
        std::iter::once(self.actor).chain(self.target)
    }

    fn era_for(self, civilization: PlayerId) -> Option<Era> {
        self.origins()
            .find(|origin| origin.civilization == civilization)
            .map(|origin| origin.era)
    }

    fn valid(self, game: &Game) -> bool {
        let has_target = matches!(
            self.artifact_type,
            ArtifactType::LandBattle | ArtifactType::NavalBattle
        );
        has_target == self.target.is_some()
            && self
                .target
                .is_none_or(|target| target.civilization != self.actor.civilization)
            && self
                .origins()
                .all(|origin| game.players.contains(origin.civilization))
    }
}

impl Site {
    /// The chosen participant’s personal era at the historical event.
    pub fn historical_era_for(&self, civilization: PlayerId) -> Option<Era> {
        self.provenance?.era_for(civilization)
    }

    pub(super) fn valid_provenance(&self, game: &Game) -> bool {
        self.provenance.is_none_or(|p| {
            p.valid(game)
                && match p.artifact_type {
                    ArtifactType::LandBattle
                    | ArtifactType::TribalVillage
                    | ArtifactType::BarbarianOutpost => self.kind == SiteKind::Antiquity,
                    ArtifactType::NavalBattle => self.kind == SiteKind::Shipwreck,
                }
                && p.origins()
                    .map(|origin| origin.civilization)
                    .eq(self.civilizations.iter().copied())
        })
    }
}

pub(super) fn valid_artifact_provenance(game: &Game) -> bool {
    let state = &game.systems.culture;
    state.artifact_provenance.iter().all(|(&id, &provenance)| {
        provenance.valid(game)
            && state.works.get(id as usize).is_some_and(|work| {
                work.kind == WorkKind::Artifact && provenance.era_for(work.origin).is_some()
            })
    })
}

pub(super) fn valid_artifact_catalog(game: &Game) -> bool {
    let state = &game.systems.culture;
    state
        .artifact_catalog_variants
        .iter()
        .all(|(&id, &ordinal)| {
            ordinal < CATALOG_VARIANT_COUNT
                && state.works.get(id as usize).is_some_and(|work| {
                    work.kind == WorkKind::Artifact
                        && work.era <= MAX_CATALOG_ERA
                        && state
                            .artifact_provenance
                            .get(&id)
                            .is_none_or(|provenance| provenance.catalog_era() == work.era)
                })
        })
}

fn choose_catalog_variant(game: &mut Game, era: Era) -> u8 {
    let state = &game.systems.culture;
    let mut counts = [0u32; CATALOG_VARIANT_COUNT as usize];
    // Destroyed artifacts still count as created instances. Old works without a
    // catalog identity never contribute to an individual variant's count.
    for (&id, &ordinal) in &state.artifact_catalog_variants {
        if state
            .works
            .get(id as usize)
            .is_some_and(|work| work.era == era)
            && let Some(count) = counts.get_mut(usize::from(ordinal))
        {
            *count += 1;
        }
    }
    let least_used = counts.iter().min().unwrap();
    let candidates: Vec<_> = (0..CATALOG_VARIANT_COUNT)
        .filter(|&ordinal| &counts[usize::from(ordinal)] == least_used)
        .collect();
    let selected = game.rng.gameplay.below(candidates.len() as u32).unwrap();
    candidates[selected as usize]
}

/// Stock Gathering Storm museums hold three artifacts, including through damage.
pub(super) fn museum_capacity(game: &Game, city: CityId, include_pillaged: bool) -> Option<u32> {
    game.cities
        .get(city)?
        .districts
        .iter()
        .filter_map(|id| game.districts.get(*id))
        .any(|district| {
            crate::production::district_completed(district)
                && district.buildings.status(MUSEUM).is_some_and(|status| {
                    include_pillaged || status == crate::model::BuildingStatus::Intact
                })
        })
        .then_some(u32::from(MUSEUM_SLOT_COUNT))
}

/// Shared occupancy semantics for bulk reconciliation and city-local admission.
/// A destroyed work does not occupy a slot; duplicate locations count once.
fn occupied_museum_slots(game: &Game) -> impl Iterator<Item = &Slot> {
    game.systems
        .culture
        .works
        .iter()
        .enumerate()
        .filter_map(|(id, work)| {
            let slot = work.location.slot()?;
            (!game.systems.culture.destroyed_works.contains(&(id as u32))
                && slot.building == MUSEUM
                && slot.index < MUSEUM_SLOT_COUNT)
                .then_some(slot)
        })
}

/// Unpillaged museum vacancies, computed without a slot/work cross product.
pub fn museum_vacancies(game: &Game) -> BTreeMap<CityId, u32> {
    count_museum_vacancies(game, false)
}

pub(super) fn count_museum_vacancies(game: &Game, include_pillaged: bool) -> BTreeMap<CityId, u32> {
    let mut result: BTreeMap<_, _> = game
        .cities
        .iter()
        .filter_map(|(id, _)| museum_capacity(game, id, include_pillaged).map(|n| (id, n)))
        .collect();
    let occupied: BTreeSet<_> = occupied_museum_slots(game).collect();
    for location in occupied {
        if let Some(count) = result.get_mut(&location.city) {
            *count = count.saturating_sub(1);
        }
    }
    result
}

pub(super) fn museum_slots(city: CityId) -> impl Iterator<Item = Slot> {
    (0..MUSEUM_SLOT_COUNT).map(move |index| Slot {
        city,
        building: MUSEUM.into(),
        index,
    })
}

/// One-city acquisition preflight. Ordinary cities and already reserved museums
/// return before scanning works; callers may carry the capacity into insertion.
pub(crate) fn archaeologist_recruitment_capacity(
    game: &Game,
    city: CityId,
) -> Result<u32, &'static str> {
    let capacity = museum_capacity(game, city, false)
        .ok_or("Archaeologist requires an unpillaged Archaeological Museum in this city")?;
    unassigned_museum_vacancies(game, city, capacity)
}

/// A ready deployment can bind to an installed Museum while it is pillaged.
pub(crate) fn archaeologist_home_capacity(game: &Game, city: CityId) -> Result<u32, &'static str> {
    let capacity = museum_capacity(game, city, true)
        .ok_or("Archaeologist requires an installed Archaeological Museum in this city")?;
    unassigned_museum_vacancies(game, city, capacity)
}

fn unassigned_museum_vacancies(
    game: &Game,
    city: CityId,
    capacity: u32,
) -> Result<u32, &'static str> {
    if game
        .systems
        .culture
        .archaeologist_museum
        .iter()
        .any(|(id, home)| {
            *home == city
                && game
                    .units
                    .get(*id)
                    .is_some_and(|u| u.kind == "archaeologist")
        })
    {
        return Err("this city's Archaeological Museum already supports an Archaeologist");
    }
    let occupied: BTreeSet<_> = occupied_museum_slots(game)
        .filter(|location| location.city == city)
        .collect();
    let vacancies = capacity.saturating_sub(occupied.len() as u32);
    (vacancies > 0)
        .then_some(vacancies)
        .ok_or("this city's Archaeological Museum has no free Artifact slots")
}

pub fn archaeologist_available(game: &Game, city: CityId) -> bool {
    archaeologist_recruitment_capacity(game, city).is_ok()
}

pub fn archaeologist_destination(game: &Game, unit: UnitId, to: &Slot) -> bool {
    game.systems.culture.archaeologist_museum.get(&unit) == Some(&to.city)
        && to.building == MUSEUM
        && to.index < MUSEUM_SLOT_COUNT
}

/// Called after authoritative mutations and before publishing a decision.
/// Full, lost, missing or cross-owner homes retire their deployment.
pub fn reconcile_archaeologists(rules: &Ruleset, game: &mut Game) {
    if game.systems.culture.archaeologist_museum.is_empty() {
        return;
    }
    let vacancies = count_museum_vacancies(game, true);
    let bindings = game.systems.culture.archaeologist_museum.clone();
    let mut used = BTreeSet::new();
    for (id, city) in bindings {
        let capacity = vacancies.get(&city).copied().unwrap_or(0);
        let valid = game
            .units
            .get(id)
            .is_some_and(|u| u.kind == "archaeologist" && owned(game, u.owner, city))
            && capacity > 0
            && used.insert(city);
        if valid {
            game.units.get_mut(id).unwrap().charges = capacity;
        } else if game
            .units
            .get(id)
            .is_some_and(|u| u.kind == "archaeologist")
        {
            crate::lifecycle::remove_unit(rules, game, id);
        } else {
            game.systems.culture.archaeologist_museum.remove(&id);
        }
    }
}

/// A city's bindings must survive until retirement, including before city removal
/// clears the culture metadata.
pub(crate) fn retire_city_archaeologists(rules: &Ruleset, game: &mut Game, city: CityId) {
    let ids: Vec<_> = game
        .systems
        .culture
        .archaeologist_museum
        .iter()
        .filter_map(|(id, home)| (*home == city).then_some(*id))
        .collect();
    for id in ids {
        crate::lifecycle::destroy_unit(rules, game, id);
    }
}

pub(super) fn validate_archaeologists(game: &Game) -> Vec<String> {
    let vacancies = count_museum_vacancies(game, true);
    let mut errors = Vec::new();
    let mut used = BTreeSet::new();
    for (id, unit) in game.units.iter().filter(|(_, u)| u.kind == "archaeologist") {
        let valid = game
            .systems
            .culture
            .archaeologist_museum
            .get(&id)
            .is_some_and(|city| {
                owned(game, unit.owner, *city)
                    && used.insert(*city)
                    && vacancies
                        .get(city)
                        .is_some_and(|n| *n > 0 && *n == unit.charges)
            });
        if !valid {
            errors.push(
                "archaeologist requires a unique owned home museum and vacancy charges".into(),
            );
        }
    }
    for id in game.systems.culture.archaeologist_museum.keys() {
        if !game
            .units
            .get(*id)
            .is_some_and(|u| u.kind == "archaeologist")
        {
            errors.push("stale archaeologist home binding".into());
        }
    }
    errors
}

/// Civic revelation is actor-local; physical visibility remains a separate query gate.
pub fn site_kind_revealed(player: &Player, kind: SiteKind) -> bool {
    player.civics.contains(kind.reveal_civic())
}

impl SiteKind {
    pub(super) const ALL: [Self; 2] = [Self::Antiquity, Self::Shipwreck];

    pub(super) fn reveal_civic(self) -> &'static str {
        match self {
            Self::Antiquity => "natural_history",
            Self::Shipwreck => "cultural_heritage",
        }
    }
}

pub fn site_revealed(game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    game.players
        .get(actor)
        .zip(game.systems.culture.sites.get(&plot))
        .is_some_and(|(player, site)| site_kind_revealed(player, site.kind))
}

pub(crate) fn visible_site<'g>(game: &'g Game, player: &Player, plot: PlotId) -> Option<&'g Site> {
    if !player.visible.contains(&plot) {
        return None;
    }
    game.systems
        .culture
        .sites
        .get(&plot)
        .filter(|site| site_kind_revealed(player, site.kind))
}

/// The excavated record reference and carried Great Work on one Archaeologist.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingArtifactChoice {
    pub site: PlotId,
    pub work: u32,
    /// Older sites can have participant IDs without full provenance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_target: Option<PlayerId>,
}

/// The first outstanding choice in the player's live unit slot order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArtifactChoice {
    pub unit: UnitId,
    pub site: PlotId,
    pub work: u32,
    pub actor: PlayerId,
    pub target: Option<PlayerId>,
}

impl ArtifactChoice {
    pub fn origins(self) -> impl Iterator<Item = PlayerId> {
        std::iter::once(self.actor).chain(self.target)
    }
}

pub(crate) fn pending_artifact_choice(game: &Game, owner: PlayerId) -> Option<ArtifactChoice> {
    let pending_choices = &game.systems.culture.pending_artifact_choices;
    if pending_choices.is_empty() {
        return None;
    }
    game.units
        .ids_for_owner_in_slot_order(owner)
        .find_map(|unit| {
            if game.units.get(unit)?.owner != owner {
                return None;
            }
            let pending = pending_choices.get(&unit)?;
            artifact_choice(game, unit, *pending)
        })
}

fn artifact_choice(
    game: &Game,
    unit: UnitId,
    pending: PendingArtifactChoice,
) -> Option<ArtifactChoice> {
    let state = &game.systems.culture;
    let work = work_moves::active_work(game, pending.work)?;
    (work.location == WorkLocation::CarriedByArchaeologist { unit }).then(|| ArtifactChoice {
        unit,
        site: pending.site,
        work: pending.work,
        actor: work.origin,
        target: state
            .artifact_provenance
            .get(&pending.work)
            .map_or(pending.legacy_target, |p| {
                p.target.map(|origin| origin.civilization)
            }),
    })
}

pub(super) fn valid_pending_artifact_choices(game: &Game) -> bool {
    let state = &game.systems.culture;
    if !state.pending_artifact_choices.is_empty() && game.ruleset_id != STOCK_RULESET_ID {
        return false;
    }
    state
        .pending_artifact_choices
        .iter()
        .all(|(&unit, &pending)| {
            artifact_choice(game, unit, pending).is_some_and(|choice| {
                game.units
                    .get(unit)
                    .is_some_and(|unit| unit.kind == "archaeologist")
                    && state.exhausted_sites.contains(&choice.site)
                    && state.works[choice.work as usize].kind == WorkKind::Artifact
                    && state.artifact_catalog_variants.contains_key(&choice.work)
                    && state
                        .artifact_provenance
                        .get(&choice.work)
                        .is_none_or(|provenance| {
                            provenance.actor.civilization == choice.actor
                                && pending.legacy_target.is_none()
                        })
                    && choice.target != Some(choice.actor)
                    && choice.origins().all(|origin| game.players.contains(origin))
            })
        })
        && state.works.iter().enumerate().all(|(id, work)| {
            let WorkLocation::CarriedByArchaeologist { unit } = work.location else {
                return true;
            };
            state.destroyed_works.contains(&(id as u32))
                || state
                    .pending_artifact_choices
                    .get(&unit)
                    .is_some_and(|pending| pending.work == id as u32)
        })
}

pub(super) fn first_vacant_museum_slot(game: &Game, home: CityId) -> Option<Slot> {
    museum_slots(home).find(|slot| free(game, slot))
}

pub(crate) struct Excavation {
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
    origin: PlayerId,
    destination: Option<Slot>,
    victim: Option<PlayerId>,
}

impl Excavation {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        command: &Command,
    ) -> Result<Self, String> {
        let player = living_major(game, actor)?;
        let stock = rules.id == STOCK_RULESET_ID;
        let (unit, plot, authored) = match command {
            Command::Excavate {
                unit,
                site,
                origin,
                to,
            } if !stock => (*unit, *site, Some((*origin, to))),
            Command::Dig { unit, site } if stock => (*unit, *site, None),
            Command::Excavate { .. } => {
                return Err("use Dig and Choose Artifact Origin with stock rules".into());
            }
            Command::Dig { .. } => return Err("Dig requires stock rules".into()),
            _ => return Err(COMMAND_PREREQUISITES.into()),
        };
        let state = &game.systems.culture;
        let site = state.sites.get(&plot).ok_or(COMMAND_PREREQUISITES)?;
        let home = *state
            .archaeologist_museum
            .get(&unit)
            .ok_or(COMMAND_PREREQUISITES)?;
        if !site_kind_revealed(player, site.kind)
            || !player.visible.contains(&plot)
            || !game.units.get(unit).is_some_and(|u| {
                u.owner == actor
                    && u.kind == "archaeologist"
                    && u.charges > 0
                    && !u.movement.is_empty()
                    && u.plot == plot
            })
            || !owned(game, actor, home)
            || museum_capacity(game, home, true).is_none()
            || state.pending_artifact_choices.contains_key(&unit)
        {
            return Err(COMMAND_PREREQUISITES.into());
        }
        let (origin, destination) = if let Some((origin, destination)) = authored {
            if !site.civilizations.contains(&origin)
                || !archaeologist_destination(game, unit, destination)
                || !free(game, destination)
            {
                return Err(COMMAND_PREREQUISITES.into());
            }
            (origin, Some(destination.clone()))
        } else {
            if first_vacant_museum_slot(game, home).is_none() {
                return Err("this city's Archaeological Museum has no free Artifact slots".into());
            }
            let origin = site
                .civilizations
                .first()
                .copied()
                .ok_or(COMMAND_PREREQUISITES)?;
            (origin, None)
        };
        let owner = game.board.get(plot).ok_or(COMMAND_PREREQUISITES)?.owner;
        if !crate::query::movement::territorial_entry_allowed(rules, game, unit, owner) {
            return Err(COMMAND_PREREQUISITES.into());
        }
        // The incident belongs to the present territorial owner.
        let victim = owner.filter(|&owner| {
            owner != actor
                && game
                    .players
                    .get(owner)
                    .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
                && !crate::systems::is_at_war(game, actor, owner)
        });
        Ok(Self {
            actor,
            unit,
            plot,
            origin,
            destination,
            victim,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        use crate::environment::{HistoricMoment, historic_moment};

        let Self {
            actor,
            unit,
            plot,
            origin,
            destination,
            victim,
        } = self;
        let site = exhaust_site(game, plot).expect("prepared excavation site");
        let stock = destination.is_none();
        let mut era = site
            .provenance
            .map_or(site.era, ArtifactProvenance::catalog_era);
        if stock {
            era = era.min(MAX_CATALOG_ERA);
        }
        let variant =
            (stock || site.provenance.is_some()).then(|| choose_catalog_variant(game, era));
        if site.kind == SiteKind::Shipwreck {
            historic_moment(game, actor, HistoricMoment::FirstShipwreck);
        }
        historic_moment(
            game,
            actor,
            HistoricMoment::Artifact {
                id: u64::from(plot.0),
            },
        );

        let state = &mut game.systems.culture;
        let id = state.works.len() as u32;
        if let Some(provenance) = site.provenance {
            state.artifact_provenance.insert(id, provenance);
        }
        if let Some(variant) = variant {
            state.artifact_catalog_variants.insert(id, variant);
        }
        let location = if let Some(destination) = destination {
            destination.into()
        } else {
            state.pending_artifact_choices.insert(
                unit,
                PendingArtifactChoice {
                    site: plot,
                    work: id,
                    legacy_target: site
                        .provenance
                        .is_none()
                        .then(|| {
                            site.civilizations
                                .into_iter()
                                .find(|&candidate| candidate != origin)
                        })
                        .flatten(),
                },
            );
            WorkLocation::CarriedByArchaeologist { unit }
        };
        state.works.push(Work {
            name: format!("Artifact from site {}", plot.0),
            creator: format!("site_{}", plot.0),
            kind: WorkKind::Artifact,
            era,
            origin,
            location,
        });
        if stock {
            let archaeologist = game.units.get_mut(unit).unwrap();
            archaeologist.mark_activity();
            archaeologist.movement = crate::MovementPoints::ZERO;
        } else {
            consume_unit(rules, game, unit);
        }
        if let Some(victim) = victim {
            crate::diplomacy::record_diplomatic_incident(
                game,
                actor,
                victim,
                crate::diplomacy::PromiseKind::StopDigging,
            );
        }
        crate::research_boosts::record(
            game,
            actor,
            crate::research_boosts::Event::Occurred(
                crate::research_boosts::Historical::ArtifactExtracted,
            ),
        );
        reconcile_archaeologists(rules, game);
        let mut trace = vec!["culture action completed".into()];
        if stock {
            trace.push("choose an Artifact origin".into());
        }
        trace
    }
}

pub(crate) struct ArtifactOriginSelection {
    actor: PlayerId,
    unit: UnitId,
    work: u32,
    origin: PlayerId,
    destination: Slot,
}

impl ArtifactOriginSelection {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        origin: PlayerId,
    ) -> Result<Self, String> {
        living_major(game, actor)?;
        if rules.id != STOCK_RULESET_ID {
            return Err("Choose Artifact Origin requires stock rules".into());
        }
        let choice = pending_artifact_choice(game, actor).ok_or("no Artifact origin to choose")?;
        if !choice.origins().any(|candidate| candidate == origin) {
            return Err("Artifact origin must be one of the recorded civilizations".into());
        }
        let &home = game
            .systems
            .culture
            .archaeologist_museum
            .get(&choice.unit)
            .filter(|&&home| {
                owned(game, actor, home) && museum_capacity(game, home, true).is_some()
            })
            .ok_or("the Archaeologist's home Archaeological Museum is unavailable")?;
        let destination = first_vacant_museum_slot(game, home)
            .ok_or("this city's Archaeological Museum has no free Artifact slots")?;
        Ok(Self {
            actor,
            unit: choice.unit,
            work: choice.work,
            origin,
            destination,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let home = self.destination.city;
        let state = &mut game.systems.culture;
        state.pending_artifact_choices.remove(&self.unit);
        let work = &mut state.works[self.work as usize];
        work.origin = self.origin;
        work.location = self.destination.into();

        if first_vacant_museum_slot(game, home).is_none() {
            let units: Vec<_> = game
                .units
                .ids_for_owner_in_slot_order(self.actor)
                .filter(|unit| game.systems.culture.archaeologist_museum.get(unit) == Some(&home))
                .collect();
            for unit in units {
                crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, unit);
            }
        }
        complete_action(rules, game)
    }
}

pub(super) fn site_kind_for_plot(plot: &Plot) -> Option<SiteKind> {
    if crate::query::is_navigable_water(plot) {
        Some(SiteKind::Shipwreck)
    } else if crate::query::is_passable_land(plot) {
        Some(SiteKind::Antiquity)
    } else {
        None
    }
}

/// Remove a canonical site and prevent its regeneration. Only an occupied site
/// creates a depletion record; callers own extraction rewards or neutral loss.
pub(crate) fn exhaust_site(game: &mut Game, plot: PlotId) -> Option<Site> {
    let site = game.systems.culture.sites.remove(&plot)?;
    game.systems.culture.exhausted_sites.insert(plot);
    Some(site)
}
