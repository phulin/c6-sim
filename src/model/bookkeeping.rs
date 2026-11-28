use super::{
    BuildingKind, BuildingStatus, CityId, DistrictId, Game, Id, PlotId, Ruleset, UnitId, UnitStore,
    shared::Shared,
};
use crate::{civilization::is_building, production::district_operational, store::StoreRevision};
use std::{
    collections::BTreeMap,
    marker::PhantomData,
    sync::{OnceLock, RwLock},
};

#[derive(Clone, Debug, Default)]
pub(crate) struct Bitmap<I> {
    words: Vec<u64>,
    len: usize,
    ids: PhantomData<I>,
}

pub(crate) type PlotBitmap = Bitmap<PlotId>;

impl<I: Id> Bitmap<I> {
    pub(crate) fn new(len: usize) -> Self {
        Self {
            words: vec![0; len.div_ceil(64)],
            len,
            ids: PhantomData,
        }
    }

    #[inline]
    pub(crate) fn contains(&self, id: I) -> Option<bool> {
        let index = id.index();
        (index < self.len).then(|| self.words[index / 64] & (1 << (index % 64)) != 0)
    }

    /// Set the bit and return whether it was newly set, or no value outside the domain.
    #[inline]
    pub(crate) fn insert(&mut self, id: I) -> Option<bool> {
        let index = id.index();
        (index < self.len).then(|| {
            let word = &mut self.words[index / 64];
            let bit = 1 << (index % 64);
            let added = *word & bit == 0;
            *word |= bit;
            added
        })
    }

    pub(crate) fn clear(&mut self) {
        self.words.fill(0);
    }

    pub(crate) fn resize(&mut self, len: usize) {
        self.words.resize(len.div_ceil(64), 0);
        let remainder = len % 64;
        if len < self.len && remainder != 0 {
            *self.words.last_mut().unwrap() &= (1 << remainder) - 1;
        }
        self.len = len;
    }

    fn ids(&self) -> impl Iterator<Item = I> + '_ {
        self.words.iter().enumerate().flat_map(|(index, &word)| {
            let mut bits = word;
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let bit = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                Some(I::from_index(index * 64 + bit))
            })
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum BuildingMembership {
    Installed,
    Operating,
}

#[derive(Debug)]
struct CityBuildingMasks {
    districts: Vec<DistrictId>,
    installed: Bitmap<BuildingKind>,
    operating: Bitmap<BuildingKind>,
}

#[derive(Debug)]
struct BuildingMasks {
    inputs: [StoreRevision; 2],
    cities: Vec<Option<CityBuildingMasks>>,
}

impl BuildingMasks {
    fn inputs(game: &Game) -> [StoreRevision; 2] {
        [game.cities.revision(), game.districts.revision()]
    }

    fn new(game: &Game, inputs: [StoreRevision; 2]) -> Self {
        let cities = game
            .cities
            .slots()
            .map(|data| {
                let data = data?;
                let mut masks = CityBuildingMasks {
                    districts: data.districts.clone(),
                    installed: Bitmap::new(BuildingKind::ALL.len()),
                    operating: Bitmap::new(BuildingKind::ALL.len()),
                };
                for district in data
                    .districts
                    .iter()
                    .filter_map(|&id| game.districts.get(id))
                {
                    let operational = district_operational(district);
                    for (kind, status) in district.buildings.entries() {
                        masks.installed.insert(kind);
                        if operational && status == BuildingStatus::Intact {
                            masks.operating.insert(kind);
                        }
                    }
                }
                Some(masks)
            })
            .collect();
        Self { inputs, cities }
    }

    fn matches_inputs(&self, game: &Game, city: CityId, inputs: [StoreRevision; 2]) -> bool {
        let [cities, districts] = inputs;
        if self.inputs[1] != districts {
            return false;
        }
        // Most city edits change stocks or yields. Only this city's district
        // membership affects its masks when the districts themselves are unchanged.
        self.inputs[0] == cities
            || self
                .cities
                .get(city.index())
                .and_then(Option::as_ref)
                .map(|state| state.districts.as_slice())
                == game
                    .cities
                    .get(city)
                    .map(|state| state.districts.as_slice())
    }

    fn contains(
        &self,
        rules: &Ruleset,
        city: CityId,
        kind: BuildingKind,
        membership: BuildingMembership,
    ) -> bool {
        let Some(Some(masks)) = self.cities.get(city.index()) else {
            return false;
        };
        let mask = match membership {
            BuildingMembership::Installed => &masks.installed,
            BuildingMembership::Operating => &masks.operating,
        };
        (mask.contains(kind) == Some(true) && is_building(rules, kind, kind))
            || mask
                .ids()
                .any(|actual| actual != kind && is_building(rules, actual, kind))
    }
}

#[derive(Debug, Default)]
pub struct GameBookkeeping {
    buildings: RwLock<Option<Shared<BuildingMasks>>>,
    pub(crate) observed_plots: PlotBitmap,
    pub(crate) short_sight: Option<crate::visibility::ShortFootprints>,
    pub(crate) sight_coverage: crate::visibility::SightCoverage,
}

impl Clone for GameBookkeeping {
    fn clone(&self) -> Self {
        Self {
            buildings: RwLock::new(self.buildings.read().unwrap().clone()),
            observed_plots: PlotBitmap::default(),
            short_sight: None,
            sight_coverage: Default::default(),
        }
    }
}

impl GameBookkeeping {
    pub(super) fn rebuild(game: &mut Game) {
        let buildings = BuildingMasks::new(game, BuildingMasks::inputs(game));
        *game.bookkeeping.buildings.get_mut().unwrap() = Some(buildings.into());
        game.bookkeeping
            .observed_plots
            .resize(game.board.plots.len());
    }

    pub(super) fn contains_building(
        &self,
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        kind: BuildingKind,
        membership: BuildingMembership,
    ) -> bool {
        let inputs = BuildingMasks::inputs(game);
        let current = self.buildings.read().unwrap();
        if let Some(buildings) = current
            .as_ref()
            .filter(|masks| masks.matches_inputs(game, city, inputs))
        {
            return buildings.contains(rules, city, kind, membership);
        }
        drop(current);
        let mut current = self.buildings.write().unwrap();
        let buildings = current.get_or_insert_with(|| BuildingMasks::new(game, inputs).into());
        if !buildings.matches_inputs(game, city, inputs) {
            *buildings = BuildingMasks::new(game, inputs).into();
        }
        buildings.contains(rules, city, kind, membership)
    }
}

pub(crate) type UnitsByPlot = BTreeMap<PlotId, Shared<Vec<UnitId>>>;

/// Placed unit IDs in stable ID order. The index is derived from the unit store.
#[derive(Clone, Debug, Default)]
pub(super) struct UnitPresence {
    plots: Shared<UnitsByPlot>,
    // Raw mutable borrows can move units after returning from UnitStore. Remember
    // their old positions and reconcile just those IDs before the next lookup.
    pending: Vec<(UnitId, PlotId)>,
    refreshed: OnceLock<Shared<UnitsByPlot>>,
}

impl UnitPresence {
    pub(super) fn record_mutable_borrow(&mut self, id: UnitId, previous_plot: PlotId) {
        self.adopt_refreshed();
        self.pending.push((id, previous_plot));
    }

    pub(super) fn adopt_refreshed(&mut self) {
        if let Some(plots) = self.refreshed.take() {
            self.plots = plots;
            self.pending.clear();
        }
    }

    fn repair(&self, current: impl Fn(UnitId) -> PlotId) -> Shared<UnitsByPlot> {
        let mut plots = self.plots.clone();
        for &(id, before) in &self.pending {
            let after = current(id);
            if before != after {
                Self::remove_at(&mut plots, id, before);
                Self::insert_at(&mut plots, id, after);
            }
        }
        plots
    }

    pub(super) fn synchronize(&mut self, current: impl Fn(UnitId) -> PlotId) {
        self.adopt_refreshed();
        if !self.pending.is_empty() {
            self.plots = self.repair(current);
            self.pending.clear();
        }
    }

    pub(super) fn plots(&self, units: &UnitStore) -> &UnitsByPlot {
        if self.pending.is_empty() {
            &self.plots
        } else {
            self.refreshed
                .get_or_init(|| self.repair(|id| units.get(id).unwrap().plot))
        }
    }

    pub(super) fn insert(&mut self, id: UnitId, plot: PlotId) {
        Self::insert_at(&mut self.plots, id, plot);
    }

    pub(super) fn remove(&mut self, id: UnitId, plot: PlotId) {
        Self::remove_at(&mut self.plots, id, plot);
    }

    fn insert_at(plots: &mut UnitsByPlot, id: UnitId, plot: PlotId) {
        let ids = plots.entry(plot).or_default();
        if let Err(index) = ids.binary_search(&id) {
            ids.insert(index, id);
        }
    }

    fn remove_at(plots: &mut UnitsByPlot, id: UnitId, plot: PlotId) {
        if let Some(ids) = plots.get_mut(&plot)
            && let Ok(index) = ids.binary_search(&id)
        {
            ids.remove(index);
            if ids.is_empty() {
                plots.remove(&plot);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{City, District, PlayerId, Unit, UnplacedUnit, UnplacedUnitReadiness},
        ordinary_content::has_building,
        production::ConstructionStatus,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn plot_bitmap_distinguishes_unset_and_out_of_bounds_plots() {
        let mut bits = PlotBitmap::new(65);
        assert_eq!(bits.insert(PlotId(63)), Some(true));
        assert_eq!(bits.insert(PlotId(64)), Some(true));
        assert_eq!(bits.insert(PlotId(64)), Some(false));
        assert_eq!(bits.contains(PlotId(62)), Some(false));
        assert_eq!(bits.contains(PlotId(63)), Some(true));
        assert_eq!(bits.contains(PlotId(64)), Some(true));
        assert_eq!(bits.contains(PlotId(65)), None);
        assert_eq!(bits.insert(PlotId(u32::MAX)), None);
        bits.resize(64);
        bits.resize(65);
        assert_eq!(bits.contains(PlotId(63)), Some(true));
        assert_eq!(bits.contains(PlotId(64)), Some(false));
        bits.clear();
        assert_eq!(bits.contains(PlotId(63)), Some(false));
        assert_eq!(bits.contains(PlotId(64)), Some(false));
    }

    #[test]
    fn city_building_masks_follow_membership_damage_and_snapshot_rebuild() {
        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let city = game.cities.insert(City::default());
        let district = game.districts.insert(District {
            city,
            buildings: [BuildingKind::Sukiennice].into_iter().collect(),
            construction: ConstructionStatus::Placed,
            ..Default::default()
        });
        let stock_market =
            |rules: &Ruleset, game: &Game| has_building(rules, game, city, BuildingKind::Market);
        let installed_market = |rules: &Ruleset, game: &Game| {
            game.city_has_installed_building(rules, city, BuildingKind::Market)
        };

        assert!(!installed_market(&rules, &game));
        game.cities.get_mut(city).unwrap().districts.push(district);
        assert!(installed_market(&rules, &game));
        assert!(!stock_market(&rules, &game));
        let before = game.bookkeeping.buildings.read().unwrap().clone().unwrap();
        game.cities.get_mut(city).unwrap().hp = 100;
        assert!(installed_market(&rules, &game));
        let after = game.bookkeeping.buildings.read().unwrap().clone().unwrap();
        assert!(std::ptr::eq(&*before, &*after));

        let mut branch = game.clone();
        branch.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
        assert!(stock_market(&rules, &branch));
        assert!(!stock_market(&rules, &game));
        let live = branch.districts.get_mut(district).unwrap();
        live.buildings.set_pillaged(BuildingKind::Sukiennice, true);
        assert!(!stock_market(&rules, &branch));
        let live = branch.districts.get_mut(district).unwrap();
        live.buildings.set_pillaged(BuildingKind::Sukiennice, false);
        live.set_pillaged(true);
        assert!(!stock_market(&rules, &branch));
        assert!(installed_market(&rules, &branch));
        branch
            .districts
            .get_mut(district)
            .unwrap()
            .set_pillaged(false);

        let saved = serde_json::to_string(&branch).unwrap();
        assert!(!saved.contains("\"bookkeeping\"") && !saved.contains("\"revision\""));
        let mut restored: Game = serde_json::from_str(&saved).unwrap();
        assert_eq!(serde_json::to_string(&restored).unwrap(), saved);
        assert!(stock_market(&rules, &restored));
        rules
            .unique_content
            .buildings
            .remove(BuildingKind::Sukiennice);
        assert!(!stock_market(&rules, &restored));
        assert!(has_building(
            &rules,
            &restored,
            city,
            BuildingKind::Sukiennice
        ));
        restored.districts = Default::default();
        assert!(!has_building(
            &rules,
            &restored,
            city,
            BuildingKind::Sukiennice
        ));
    }

    #[test]
    fn unit_presence_tracks_public_edits_and_structural_changes_and_survives_load() {
        let mut units = UnitStore::new();
        let [first, second, third] = [10, 20, 30].map(PlotId);
        let a = units.insert(Unit {
            plot: first,
            ..Default::default()
        });
        let b = units.insert(Unit {
            plot: first,
            ..Default::default()
        });
        let reserved = units.insert_unplaced(UnplacedUnit {
            owner: PlayerId(0),
            ..Default::default()
        });
        let ids_at =
            |units: &UnitStore, plot| units.units_at(plot).map(|(id, _)| id).collect::<Vec<_>>();

        assert_eq!(ids_at(&units, first), [a, b]);
        units.get_mut(a).unwrap().plot = second;
        units.get_mut(a).unwrap().plot = third;
        units.get_mut(b).unwrap().plot = second;
        assert!(ids_at(&units, first).is_empty());
        assert_eq!(ids_at(&units, second), [b]);
        assert_eq!(ids_at(&units, third), [a]);

        let mut fork = units.clone();
        let mut both = fork.iter_mut();
        let (_, a_mut) = both.next().unwrap();
        let (_, b_mut) = both.next().unwrap();
        a_mut.plot = first;
        b_mut.plot = first;
        drop(both);
        assert_eq!(ids_at(&fork, first), [a, b]);
        assert_eq!(ids_at(&units, second), [b]);

        units.relocate(b, third).unwrap();
        units.place_unplaced_aircraft(
            reserved,
            third,
            UnplacedUnitReadiness {
                movement: crate::MovementPoints::ZERO,
                attacks_remaining: 0,
            },
        );
        assert_eq!(ids_at(&units, third), [a, b, reserved]);
        assert_eq!(units.ids_at_plot_in_entry_order(third), [a, b, reserved]);
        units.place(a, third).unwrap();
        assert_eq!(units.ids_at_plot_in_entry_order(third), [b, reserved, a]);
        units.remove(b).unwrap();
        let saved = serde_json::to_value(&units).unwrap();
        assert!(saved.get("presence").is_none());
        let restored: UnitStore = serde_json::from_value(saved).unwrap();
        assert_eq!(ids_at(&restored, third), [a, reserved]);
        assert_eq!(restored.ids_at_plot_in_entry_order(third), [reserved, a]);
    }
}
