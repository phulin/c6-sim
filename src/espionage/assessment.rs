//! Borrowed eligibility facts. Observed facts never consult hidden defenses or inventory.
use super::*;

enum Facts<'a> {
    Truth(&'a Game),
    Observed(&'a crate::visibility::Observation),
    Borrowed(&'a Game, &'a Player),
}

pub(super) struct Assessment<'a> {
    actor: PlayerId,
    id: UnitId,
    spy: Option<&'a Spy>,
    facts: Facts<'a>,
    control_changed: bool,
}

impl<'a> Assessment<'a> {
    pub(super) fn truth(game: &'a Game, actor: PlayerId, id: UnitId) -> Self {
        Self {
            actor,
            id,
            spy: game.systems.espionage.spies.get(&id),
            facts: Facts::Truth(game),
            control_changed: game
                .systems
                .espionage
                .spies
                .get(&id)
                .and_then(|s| location(&s.status))
                .is_some_and(|(city, owner)| {
                    game.cities.get(city).is_none_or(|c| c.owner != owner)
                }),
        }
    }

    pub(super) fn observed(
        o: &'a crate::visibility::Observation,
        id: UnitId,
        hosts: &BTreeMap<CityId, Option<PlayerId>>,
    ) -> Self {
        Self {
            actor: o.player_id,
            id,
            spy: o.espionage.agents.get(&id),
            facts: Facts::Observed(o),
            control_changed: o
                .espionage
                .agents
                .get(&id)
                .and_then(|s| location(&s.status))
                .is_some_and(|(city, owner)| {
                    hosts
                        .get(&city)
                        .copied()
                        .flatten()
                        .is_some_and(|current| current != owner)
                }),
        }
    }

    pub(super) fn borrowed(
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        id: UnitId,
        spy: Option<&'a Spy>,
    ) -> Self {
        Self {
            actor,
            id,
            spy,
            facts: Facts::Borrowed(game, player),
            control_changed: spy
                .and_then(|s| location(&s.status))
                .is_some_and(|(city, owner)| {
                    travel::Map::new(game, actor)
                        .and_then(|map| map.observed_host(city))
                        .is_some_and(|known| known != owner)
                }),
        }
    }

    fn host_allowed(&self, owner: PlayerId) -> bool {
        match self.facts {
            Facts::Truth(g) => allowed_host(g, self.actor, owner),
            Facts::Observed(o) => !o.espionage.barred_hosts.contains(&owner),
            Facts::Borrowed(g, p) => !p.met.contains(&owner) || allowed_host(g, self.actor, owner),
        }
    }

    pub(super) fn start(
        &self,
        mission: Mission,
        district: Option<DistrictId>,
    ) -> Result<(CityId, PlayerId), String> {
        let s = self.spy.ok_or("deploy spy first")?;
        let MissionState::Ready { city, owner } = s.status else {
            return Err("spy must be established".into());
        };
        // Missing observer knowledge is conditional, never a hidden-state rejection.
        if self.control_changed {
            return Err("city control changed".into());
        }
        let (kind, prohibited, friendship, own_suzerain, turn) = match self.facts {
            Facts::Truth(g) => (
                g.players.get(owner).ok_or("missing host")?.kind,
                !crate::congress::mission_allowed(g, mission),
                g.diplomacy
                    .relation(self.actor, owner)
                    .is_some_and(|r| r.friendship),
                crate::diplomacy::suzerain(g, owner) == Some(self.actor),
                g.turn,
            ),
            Facts::Borrowed(g, p) => {
                // Contact kind, the actor's friendships and suzerainty, and
                // Congress restrictions are disclosed in the full observation.
                let met = p.met.contains(&owner);
                (
                    met.then(|| g.players.get(owner))
                        .flatten()
                        .map_or(PlayerKind::Major, |host| host.kind),
                    !crate::congress::mission_allowed(g, mission),
                    met && g
                        .diplomacy
                        .relation(self.actor, owner)
                        .is_some_and(|r| r.friendship),
                    met && g.systems.diplomacy.city_states.contains_key(&owner)
                        && crate::diplomacy::suzerain(g, owner) == Some(self.actor),
                    g.turn,
                )
            }
            Facts::Observed(o) => (
                o.known_players
                    .get(&owner)
                    .map_or(PlayerKind::Major, |p| p.kind),
                o.espionage.prohibited_missions.contains(&mission),
                o.domains
                    .diplomacy
                    .as_ref()
                    .and_then(|d| d.eligibility.peers.get(&owner))
                    .is_some_and(|p| p.relation.friendship),
                o.domains.diplomacy.as_ref().is_some_and(|d| {
                    d.governors_citystates
                        .city_states
                        .iter()
                        .any(|s| s.player == owner && s.known_suzerain == Some(self.actor))
                }),
                o.turn,
            ),
        };
        if !self.host_allowed(owner)
            || !host_allows_mission(self.actor, owner, kind, mission)
            || prohibited
            || mission == Mission::FomentUnrest && friendship
            || mission == Mission::FabricateScandal && own_suzerain
        {
            return Err("mission unavailable for this host".into());
        }
        let duplicate = |id, spy: &Spy| {
            id != self.id
                && spy.owner == self.actor
                && matches!(spy.status, MissionState::Active { city: host, mission: active, district: guarded, due, .. }
                if host == city && active == mission && due > turn && (mission != Mission::Counterspy || guarded == district))
        };
        let assigned = match self.facts {
            Facts::Truth(g) | Facts::Borrowed(g, _) => g
                .systems
                .espionage
                .spies
                .iter()
                .any(|(&id, s)| duplicate(id, s)),
            Facts::Observed(o) => o.espionage.agents.iter().any(|(&id, s)| duplicate(id, s)),
        };
        if assigned {
            return Err("mission already assigned in this city".into());
        }
        if mission == Mission::Counterspy {
            let functioning =
                |d: &District| d.city == city && crate::production::district_operational(d);
            let invalid = district.is_some_and(|id| match self.facts {
                Facts::Truth(g) => g.districts.get(id).is_none_or(|d| !functioning(d)),
                Facts::Borrowed(g, _) => g.districts.get(id).is_none_or(|d| {
                    !functioning(d)
                        || !g.cities.get(city).is_some_and(|host| {
                            host.owner == self.actor && host.districts.contains(&id)
                        })
                }),
                Facts::Observed(o) => o
                    .owned_districts
                    .iter()
                    .find(|(key, _)| *key == id)
                    .is_none_or(|(_, d)| !functioning(d)),
            });
            if invalid {
                return Err("own functioning district required".into());
            }
        } else if let Some(kind) = mission_def(mission).district {
            if !district
                .is_some_and(|id| s.intel.iter().any(|d| d.district == id && d.kind == kind))
            {
                return Err("reconnoitered mission district required".into());
            }
        } else if district.is_some() {
            return Err("mission does not target a district".into());
        }
        Ok((city, owner))
    }
}
