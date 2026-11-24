//! Borrowed eligibility facts. Observed facts never consult hidden defenses or inventory.
use super::*;

enum Facts<'a> {
    Truth(&'a Game),
    Borrowed(&'a Game, &'a Player),
}

pub(super) struct Assessment<'a> {
    actor: PlayerId,
    id: UnitId,
    spy: Option<&'a Spy>,
    facts: Facts<'a>,
    control_changed: bool,
    stock: bool,
}

impl<'a> Assessment<'a> {
    pub(super) fn truth(rules: &Ruleset, game: &'a Game, actor: PlayerId, id: UnitId) -> Self {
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
            stock: rules.id == crate::content::STOCK_RULESET_ID,
        }
    }

    pub(super) fn borrowed(
        rules: &Ruleset,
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
            stock: rules.id == crate::content::STOCK_RULESET_ID,
        }
    }

    fn game(&self) -> &'a Game {
        match self.facts {
            Facts::Truth(game) | Facts::Borrowed(game, _) => game,
        }
    }

    pub(super) fn escape(&self, route: EscapeRoute) -> Result<(), &'static str> {
        let spy = self.spy.ok_or("spy not deployed")?;
        let MissionState::EscapeChoice { city, .. } = spy.status else {
            return Err("no pending escape");
        };
        if self.stock {
            // The escape popup discloses exact completed transport districts in its host city.
            if route == EscapeRoute::Foot
                || completed_districts(self.game(), city).any(|d| d.kind == route.stock_district())
            {
                return Ok(());
            }
            return Err("escape route requires its completed transport district");
        }
        if route
            .district()
            .is_none_or(|kind| spy.intel.iter().any(|d| d.kind == kind))
        {
            Ok(())
        } else {
            Err("escape route requires a reconnoitered transport district")
        }
    }

    pub(super) fn can_offer(&self, mission: Mission, district: Option<DistrictId>) -> bool {
        let Ok((city, _)) = self.start(mission, district) else {
            return false;
        };
        if !self.stock || mission != Mission::Counterspy {
            return true;
        }
        let game = self.game();
        let Some(plot) = target_plot(game, city, district) else {
            return false;
        };
        // The wire accepts a City Center alias. The menu lists its district once.
        if district.is_none()
            && game.cities.get(city).is_some_and(|host| {
                host.districts.iter().any(|&id| {
                    game.districts
                        .get(id)
                        .is_some_and(|district| district.plot == plot)
                })
            })
        {
            return false;
        }
        !game.units.ids_for_owner_in_slot_order(self.actor).any(|id| {
            game.units.get(id).is_some_and(|unit| unit.kind == "spy" && unit.hp > 0)
                && game.systems.espionage.spies.get(&id).is_some_and(|spy| {
                    matches!(spy.status, MissionState::Active { city, district, mission: Mission::Counterspy, .. }
                        if target_plot(game, city, district) == Some(plot))
                })
        })
    }

    fn host_allowed(&self, owner: PlayerId) -> bool {
        match self.facts {
            Facts::Truth(g) => allowed_host(g, self.actor, owner),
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
        };
        if !self.host_allowed(owner)
            || !host_allows_mission(self.actor, owner, kind, mission)
            || prohibited
            || !self.stock && mission == Mission::FomentUnrest && friendship
            || mission == Mission::FabricateScandal && own_suzerain
        {
            return Err("mission unavailable for this host".into());
        }
        if self.stock
            && mission == Mission::NeutralizeGovernor
            && let Facts::Truth(game) = self.facts
            && crate::diplomacy::neutralizable_governor(game, city).is_none()
        {
            return Err(
                "Neutralize Governor requires a Governor assigned by the city's owner".into(),
            );
        }
        if self.stock && mission == Mission::Counterspy {
            let game = self.game();
            let host = game
                .cities
                .get(city)
                .filter(|host| host.owner == self.actor)
                .ok_or("own city required")?;
            let plot = if let Some(id) = district {
                game.districts
                    .get(id)
                    .filter(|d| {
                        d.city == city
                            && host.districts.contains(&id)
                            && crate::production::district_completed(d)
                    })
                    .map(|d| d.plot)
                    .ok_or("own completed district required")?
            } else {
                host.plot
            };
            if crate::air::fallout_at(game, plot) {
                return Err("Counterspy target has Fallout".into());
            }
            return Ok((city, owner));
        }

        let duplicate = |id, spy: &Spy| {
            id != self.id
                && spy.owner == self.actor
                && matches!(spy.status, MissionState::Active { city: host, mission: active, district: guarded, due, .. }
                if host == city && active == mission && due > turn && (mission != Mission::Counterspy || guarded == district))
        };
        let assigned = self
            .game()
            .systems
            .espionage
            .spies
            .iter()
            .any(|(&id, s)| duplicate(id, s));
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
