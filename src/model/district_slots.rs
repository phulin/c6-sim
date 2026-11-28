use super::{District, Game};
use crate::ids::{CityId, DistrictId, PlayerId, PlotId};
use crate::model::DistrictKind;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Stock district iteration visits live owner-local slots in ascending order.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct DistrictOwnerSlots {
    slots: Vec<Option<DistrictSlotEntry>>,
    free: Vec<usize>,
    next_registration: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum DistrictSlotSite {
    District(DistrictId),
    Wonder(PlotId),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct DistrictSlotEntry {
    site: DistrictSlotSite,
    registration: u64,
}

impl DistrictOwnerSlots {
    pub(super) fn insert(&mut self, site: DistrictSlotSite) {
        let entry = DistrictSlotEntry {
            site,
            registration: self.next_registration,
        };
        self.next_registration = self.next_registration.saturating_add(1);
        if let Some(slot) = self
            .free
            .pop()
            .and_then(|slot| self.slots.get_mut(slot))
            .filter(|slot| slot.is_none())
        {
            *slot = Some(entry);
        } else {
            self.slots.push(Some(entry));
        }
    }

    fn remove(&mut self, site: DistrictSlotSite) {
        if let Some(slot) = self
            .slots
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry.site == site))
        {
            self.slots[slot] = None;
            self.free.push(slot);
        }
    }
}

impl Game {
    pub(crate) fn district_owner_slots_valid(&self) -> bool {
        let Some(rosters) = &self.systems.district_owner_slots else {
            return true;
        };
        if self.ruleset_id != crate::content::STOCK_RULESET_ID {
            return false;
        }
        let mut tracked = BTreeSet::new();
        rosters.iter().all(|(&owner, roster)| {
            let free: BTreeSet<_> = roster.free.iter().copied().collect();
            let mut registrations = BTreeSet::new();
            self.players.contains(owner)
                && free.len() == roster.free.len()
                && free.iter().all(|&slot| slot < roster.slots.len())
                && roster
                    .slots
                    .iter()
                    .enumerate()
                    .all(|(slot, entry)| match entry {
                        None => free.contains(&slot),
                        Some(entry) => {
                            !free.contains(&slot)
                                && entry.registration < roster.next_registration
                                && registrations.insert(entry.registration)
                                && tracked.insert(entry.site)
                                && self.district_slot_owner(entry.site) == Some(owner)
                        }
                    })
        })
    }

    fn district_slot_owner(&self, site: DistrictSlotSite) -> Option<PlayerId> {
        let city = match site {
            DistrictSlotSite::District(id) => self.districts.get(id)?.city,
            DistrictSlotSite::Wonder(plot) => self.world.wonder_sites.get(&plot)?.city,
        };
        Some(self.cities.get(city)?.owner)
    }

    pub(crate) fn remove_district(&mut self, id: DistrictId) -> Option<District> {
        let owner = self
            .cities
            .get(self.districts.get(id)?.city)
            .map(|city| city.owner);
        self.ensure_stock_district_slots();
        if let (Some(owner), Some(slots)) = (owner, &mut self.systems.district_owner_slots)
            && let Some(roster) = slots.get_mut(&owner)
        {
            roster.remove(DistrictSlotSite::District(id));
        }
        self.districts.remove(id)
    }

    pub(crate) fn register_wonder_district(&mut self, owner: PlayerId, plot: PlotId) {
        self.ensure_stock_district_slots();
        if let Some(slots) = &mut self.systems.district_owner_slots {
            slots
                .entry(owner)
                .or_default()
                .insert(DistrictSlotSite::Wonder(plot));
        }
    }

    pub(crate) fn forget_wonder_district(&mut self, city: CityId, plot: PlotId) {
        let owner = self.cities.get(city).map(|city| city.owner);
        self.ensure_stock_district_slots();
        if let (Some(owner), Some(slots)) = (owner, &mut self.systems.district_owner_slots)
            && let Some(roster) = slots.get_mut(&owner)
        {
            roster.remove(DistrictSlotSite::Wonder(plot));
        }
    }

    pub(crate) fn release_city_district_slots(&mut self, city: CityId) -> Vec<DistrictSlotSite> {
        self.ensure_stock_district_slots();
        let state = self.cities.get(city).unwrap();
        let owner = state.owner;
        let sites = self.city_districts_in_append_order(city);
        let mut completed_wonders: Vec<_> = sites
            .iter()
            .filter_map(|&site| {
                let DistrictSlotSite::Wonder(plot) = site else {
                    return None;
                };
                let wonder = self.world.wonder_sites.get(&plot)?;
                (wonder.status == crate::production::ConstructionStatus::Complete)
                    .then_some((site, wonder.kind.as_str()))
            })
            .collect();
        completed_wonders.sort_by_key(|&(_, kind)| {
            let position = crate::standard_rules::definition_order::WONDERS
                .iter()
                .position(|&row| row == kind);
            (position.unwrap_or(usize::MAX), kind)
        });
        if let Some(roster) = self
            .systems
            .district_owner_slots
            .as_mut()
            .and_then(|slots| slots.get_mut(&owner))
        {
            // Building removal releases completed Wonder sites before the city
            // destroys the remaining district records in reverse append order.
            for site in
                completed_wonders.iter().map(|&(site, _)| site).chain(
                    sites.iter().rev().copied().filter(|site| {
                        !completed_wonders.iter().any(|&(wonder, _)| wonder == *site)
                    }),
                )
            {
                roster.remove(site);
            }
        }
        sites
    }

    pub(crate) fn restore_city_district_slots(
        &mut self,
        city: CityId,
        sites: Vec<DistrictSlotSite>,
    ) {
        let state = self.cities.get(city).unwrap();
        let center = |site: &DistrictSlotSite| matches!(site, DistrictSlotSite::District(id) if self.districts.get(*id).is_some_and(|d| d.kind == DistrictKind::CityCenter));
        let replay = sites
            .iter()
            .filter(|site| center(site))
            .chain(sites.iter().filter(|site| !center(site)))
            .copied()
            .filter(|site| match site {
                DistrictSlotSite::District(id) => self
                    .districts
                    .get(*id)
                    .is_some_and(|d| d.city == city && crate::production::district_completed(d)),
                DistrictSlotSite::Wonder(plot) => {
                    self.world.wonder_sites.get(plot).is_some_and(|site| {
                        site.city == city
                            && site.status == crate::production::ConstructionStatus::Complete
                    })
                }
            });
        if let Some(slots) = &mut self.systems.district_owner_slots {
            let roster = slots.entry(state.owner).or_default();
            for site in replay {
                roster.insert(site);
            }
        }
    }

    pub(super) fn ensure_stock_district_slots(&mut self) {
        if self.ruleset_id == crate::content::STOCK_RULESET_ID
            && self.systems.district_owner_slots.is_none()
        {
            let mut slots = BTreeMap::<_, DistrictOwnerSlots>::new();
            // Earlier snapshots have stable IDs but no district allocation history.
            for (id, district) in self.districts.iter() {
                if let Some(city) = self.cities.get(district.city) {
                    slots
                        .entry(city.owner)
                        .or_default()
                        .insert(DistrictSlotSite::District(id));
                }
            }
            for (&plot, site) in &self.world.wonder_sites {
                if let Some(city) = self.cities.get(site.city) {
                    slots
                        .entry(city.owner)
                        .or_default()
                        .insert(DistrictSlotSite::Wonder(plot));
                }
            }
            self.systems.district_owner_slots = Some(slots);
        }
    }

    fn stock_district_slots(&self, owner: PlayerId) -> impl Iterator<Item = DistrictSlotEntry> {
        self.systems
            .district_owner_slots
            .as_ref()
            .and_then(|slots| slots.get(&owner))
            .into_iter()
            .flat_map(|roster| roster.slots.iter().flatten().copied())
    }

    pub(crate) fn stock_districts_in_order(&self, owner: PlayerId) -> Vec<DistrictSlotSite> {
        let mut sites: Vec<_> = self
            .stock_district_slots(owner)
            .map(|entry| entry.site)
            .collect();
        let tracked: BTreeSet<_> = sites.iter().copied().collect();
        // Include stable IDs for older snapshots and direct scenario construction.
        let untracked: BTreeSet<_> = self
            .players
            .get(owner)
            .into_iter()
            .flat_map(|player| player.cities.iter())
            .filter_map(|&id| self.cities.get(id))
            .flat_map(|city| city.districts.iter().copied())
            .map(DistrictSlotSite::District)
            .chain(self.world.wonder_sites.iter().filter_map(|(&plot, site)| {
                (self.cities.get(site.city)?.owner == owner)
                    .then_some(DistrictSlotSite::Wonder(plot))
            }))
            .filter(|site| !tracked.contains(site))
            .collect();
        sites.extend(untracked);
        sites
    }

    fn city_districts_in_append_order(&self, city: CityId) -> Vec<DistrictSlotSite> {
        let state = self.cities.get(city).unwrap();
        let registrations: BTreeMap<_, _> = self
            .stock_district_slots(state.owner)
            .map(|entry| (entry.site, entry.registration))
            .collect();
        let mut sites: Vec<_> = state
            .districts
            .iter()
            .copied()
            .map(DistrictSlotSite::District)
            .chain(self.world.wonder_sites.iter().filter_map(|(&plot, site)| {
                (site.city == city).then_some(DistrictSlotSite::Wonder(plot))
            }))
            .collect();
        sites.sort_by_key(|site| registrations.get(site).copied());
        sites
    }
}
