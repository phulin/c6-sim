use super::*;
use crate::rules::{Domain, UnitClass};

impl PlayerView<'_> {
    pub(crate) fn npc_production_orders(
        &self,
        cities: Vec<CityId>,
        required: bool,
    ) -> Vec<Command> {
        use ConstructionCategory::{Buildings, Districts, Projects, Repairs, Units, Wonders};

        let construction = self.construction();
        let mut commands = Vec::new();
        for city in cities {
            let Ok(local) = construction.city(city) else {
                continue;
            };
            for category in [Units, Buildings, Projects, Districts, Wonders, Repairs] {
                for (production, choice) in local.candidates(category, ConstructionMethod::Select) {
                    if matches!(choice.availability, Availability::Unconfirmed { .. }) {
                        continue;
                    }
                    if required && local.selected_item_can_start_as_append(&production) {
                        commands.push(Command::SetProduction {
                            city,
                            production: production.clone(),
                        });
                        commands.push(Command::EditProductionQueue {
                            city,
                            edit: crate::production::QueueEdit::Append { item: production },
                        });
                    } else {
                        commands.push(Command::SetProduction { city, production });
                    }
                }
            }
        }
        commands
    }

    pub(crate) fn npc_attack_owner_disclosed(&self, target: AttackTarget) -> bool {
        let Some(known) = self.entity_knowledge() else {
            return false;
        };
        let owner = match target {
            AttackTarget::Unit(id) => known.units.current(id).map(|unit| unit.owner),
            AttackTarget::City(id) => known.cities.current(id).map(|city| city.owner),
            AttackTarget::District(id) => {
                known.districts.current(id).map(|district| district.owner)
            }
        };
        owner.is_some_and(|owner| self.npc_disclosed_owner(owner))
    }

    // The tactical export discloses access through visible borders and
    // occupants as well as established contacts.
    fn npc_disclosed_owner(&self, owner: PlayerId) -> bool {
        self.player.met.contains(&owner)
            || self.entity_knowledge().is_some_and(|known| {
                known
                    .units
                    .current_entries()
                    .any(|(_, unit)| unit.owner == owner && self.is_visible(unit.plot))
                    || known
                        .cities
                        .current_entries()
                        .any(|(_, city)| city.owner == owner && self.is_visible(city.plot))
            })
            || self.player.visible.iter().any(|&plot| {
                self.known_plot(plot)
                    .is_some_and(|tile| tile.owner == Some(owner))
            })
            || crate::query::great_person_occupants(self.game, |plot| self.is_visible(plot))
                .any(|person| person.owner == owner)
    }

    fn npc_disclosed_war(&self, owner: PlayerId) -> bool {
        self.npc_disclosed_owner(owner) && crate::query::at_war(self.game, self.actor, owner)
    }

    /// Necessary conditions for scoring orders whose domain is still exported.
    pub(crate) fn npc_may_pillage_or_repair(&self, id: UnitId, unit: &Unit) -> bool {
        let Some(definition) = self.rules.units.get(unit.kind.as_str()) else {
            return false;
        };
        if unit.movement.is_empty() {
            return false;
        }
        if crate::civilization::complete::can_coastal_raid(self.rules, self.game, id) {
            return true;
        }

        let tile = self.known_plot(unit.plot);
        if unit.charges > 0
            && workers::capabilities(self.rules, unit).repair
            && tile.is_some_and(|tile| {
                (tile.owner == Some(self.actor) || tile.owner.is_none())
                    && (tile.improvement.is_some() || tile.route_is_pillaged())
            })
        {
            return true;
        }
        if unit.embarked
            || definition.domain == Domain::Air
            || !crate::tactics::military_kind(self.rules, unit.kind.as_str())
        {
            return false;
        }
        if tile.is_some_and(|tile| {
            tile.operational_route().exists()
                || tile.improvement.is_some() && tile.owner.is_none()
                || tile.owner.is_some_and(|owner| {
                    (tile.district.is_some() || tile.improvement.is_some())
                        && self.npc_disclosed_war(owner)
                })
        }) {
            return true;
        }
        crate::trade::can_plunder_with(self.rules, self.actor, unit)
            && self.entity_knowledge().is_some_and(|sight| {
                sight.current_units_at(unit.plot).any(|(_, target)| {
                    crate::trade::is_trader(target.kind.as_str())
                        && self.npc_disclosed_war(target.owner)
                })
            })
    }

    pub(crate) fn npc_may_form(&self, id: UnitId, unit: &Unit) -> bool {
        let Some(definition) = self.rules.units.get(unit.kind.as_str()) else {
            return false;
        };
        if self.kind() == PlayerKind::CityState
            || unit.movement.is_empty()
            || definition.domain == Domain::Air
            || definition.class == UnitClass::GiantDeathRobot
            || !crate::tactics::military_kind(self.rules, unit.kind.as_str())
            || crate::diplomacy::is_levied_unit(self.game, id)
        {
            return false;
        }
        let naval = definition.domain == Domain::Sea;
        [2, 3].into_iter().any(|size| {
            self.player
                .civics
                .contains(crate::civilization::complete::formation_civic(
                    self.rules,
                    self.player,
                    naval,
                    size,
                ))
        })
    }

    pub(crate) fn npc_may_jump_or_paradrop(&self, unit: &Unit) -> bool {
        !unit.movement.is_empty()
            && self.rules.units.get(unit.kind.as_str()).is_some_and(|def| {
                def.can_paradrop && def.domain == Domain::Land && !unit.embarked
                    || def.class == UnitClass::GiantDeathRobot
                        && self.player.technologies.contains("cybernetics")
            })
    }

    pub(crate) fn npc_may_issue_quests(&self) -> bool {
        let diplomacy = &self.game.systems.diplomacy;
        self.kind() == PlayerKind::CityState
            && self.owned_cities().next().is_some()
            && self.known_players().any(|(id, contact)| {
                contact.kind == PlayerKind::Major
                    && contact.alive
                    && !contact.at_war
                    && !diplomacy.quest_completed_era.contains(&(
                        self.actor,
                        id,
                        self.game.world.era,
                    ))
                    && !diplomacy
                        .quest_failed_era
                        .contains(&(self.actor, id, self.game.world.era))
                    && !diplomacy.quest_war_suspended.contains(&(self.actor, id))
                    && !diplomacy
                        .city_states
                        .get(&self.actor)
                        .is_some_and(|state| state.quests.contains_key(&id))
            })
    }
}
