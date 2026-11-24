//! Home collections for ordinary GS-style museums; exceptional loss is simulator policy.
use super::*;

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

pub(crate) struct Excavation {
    actor: PlayerId,
    unit: UnitId,
    plot: PlotId,
    kind: SiteKind,
    era: Era,
    origin: PlayerId,
    provenance: Option<ArtifactProvenance>,
    destination: Slot,
    victim: Option<PlayerId>,
}

impl Excavation {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        unit: UnitId,
        plot: PlotId,
        origin: PlayerId,
        destination: &Slot,
    ) -> Result<Self, String> {
        let player = game.players.get(actor).ok_or("unknown culture actor")?;
        if !player.alive || player.kind != PlayerKind::Major {
            return Err("living major required".into());
        }
        let site = game
            .systems
            .culture
            .sites
            .get(&plot)
            .ok_or(COMMAND_PREREQUISITES)?;
        if !site_kind_revealed(player, site.kind)
            || !player.visible.contains(&plot)
            || !site.civilizations.contains(&origin)
            || !game.units.get(unit).is_some_and(|u| {
                u.owner == actor
                    && u.kind == "archaeologist"
                    && u.charges > 0
                    && !u.movement.is_empty()
                    && u.plot == plot
            })
            || !archaeologist_destination(game, unit, destination)
            || !owned(game, actor, destination.city)
            || museum_capacity(game, destination.city, true).is_none()
            || !free(game, destination)
        {
            return Err(COMMAND_PREREQUISITES.into());
        }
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
            kind: site.kind,
            era: site
                .provenance
                .map_or(site.era, ArtifactProvenance::catalog_era),
            origin,
            provenance: site.provenance,
            destination: destination.clone(),
            victim,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        use crate::environment::{HistoricMoment, historic_moment};

        let Self {
            actor,
            unit,
            plot,
            kind,
            era,
            origin,
            provenance,
            destination,
            victim,
        } = self;
        exhaust_site(game, plot).expect("prepared excavation site");
        let variant = provenance.map(|_| choose_catalog_variant(game, era));
        if kind == SiteKind::Shipwreck {
            historic_moment(game, actor, HistoricMoment::FirstShipwreck);
        }
        historic_moment(
            game,
            actor,
            HistoricMoment::Artifact {
                id: u64::from(plot.0),
            },
        );
        let home = destination.city;
        let state = &mut game.systems.culture;
        let id = state.works.len() as u32;
        if let Some(provenance) = provenance {
            state.artifact_provenance.insert(id, provenance);
        }
        if let Some(variant) = variant {
            state.artifact_catalog_variants.insert(id, variant);
        }
        state.works.push(Work {
            name: format!("Artifact from site {}", plot.0),
            creator: format!("site_{}", plot.0),
            kind: WorkKind::Artifact,
            era,
            origin,
            location: destination.into(),
        });
        if rules.id == crate::content::STOCK_RULESET_ID {
            let museum_full = museum_slots(home).all(|slot| !free(game, &slot));
            let archaeologist = game.units.get_mut(unit).unwrap();
            archaeologist.charges -= 1;
            archaeologist.mark_activity();
            archaeologist.movement = crate::MovementPoints::ZERO;
            if museum_full {
                crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, unit);
            }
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
        vec!["culture action completed".into()]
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
