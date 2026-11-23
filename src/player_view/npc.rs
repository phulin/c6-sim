use super::*;
use crate::engine::Currency;

impl PlayerView<'_> {
    /// Whether the plot currently shows a Tribal Village.
    pub fn visible_tribal_village(&self, plot: PlotId) -> bool {
        self.movement_facts().visible_village(plot)
    }

    /// Whether the plot currently shows a Barbarian Outpost.
    pub fn visible_barbarian_outpost(&self, plot: PlotId) -> bool {
        self.movement_facts().visible_outpost(plot)
    }

    /// The NPC mission assigned to one of this player's units, if any.
    pub fn known_npc_mission(&self, unit: UnitId) -> Option<crate::npc::UnitMission> {
        crate::npc::PolicyFacts::borrowed(self.rules, self.game, self.actor, self.player, None)
            .mission(unit)
    }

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

    pub(crate) fn npc_city_economy_orders(&self, domain: bool) -> Vec<Command> {
        let mut cities: Vec<_> = self.owned_cities().map(|(city, _)| city).collect();
        cities.sort_unstable();
        cities
            .into_iter()
            .filter_map(|city| self.city_economy_choices(city))
            .flat_map(|choices| {
                if domain {
                    choices
                        .options()
                        .into_iter()
                        .filter(is_city_economy)
                        .collect()
                } else {
                    choices.primitive_options().collect::<Vec<_>>()
                }
            })
            .collect()
    }

    pub(crate) fn npc_construction_orders(&self) -> Vec<Command> {
        use ConstructionCategory::{Buildings, Districts, Units};

        if self.player.gold <= 0 && self.player.faith <= 0 {
            return Vec::new();
        }
        let construction = self.construction();
        let mut cities: Vec<_> = self.owned_cities().map(|(city, _)| city).collect();
        cities.sort_unstable();
        let mut commands = Vec::new();
        for city in cities {
            let Ok(local) = construction.city(city) else {
                continue;
            };
            for category in [Units, Buildings, Districts] {
                let mut purchases = Vec::new();
                for currency in [Currency::Gold, Currency::Faith] {
                    purchases.extend(
                        local
                            .candidates(category, ConstructionMethod::Purchase(currency))
                            .into_iter()
                            .filter(|(_, choice)| {
                                !matches!(choice.availability, Availability::Unconfirmed { .. })
                            })
                            .map(|(item, _)| (item, currency)),
                    );
                }
                // The construction stream enumerates methods for each item.
                purchases.sort_by(|(left, _), (right, _)| match (left, right) {
                    (Production::Unit(left), Production::Unit(right)) => left.cmp(right),
                    (Production::Building(left), Production::Building(right)) => left.cmp(right),
                    (
                        Production::District {
                            kind: left,
                            plot: a,
                            ..
                        },
                        Production::District {
                            kind: right,
                            plot: b,
                            ..
                        },
                    ) => (a, left).cmp(&(b, right)),
                    _ => unreachable!("purchases share their construction category"),
                });
                commands.extend(
                    purchases
                        .into_iter()
                        .map(|(item, currency)| Command::Purchase {
                            city,
                            item,
                            currency,
                        }),
                );
            }
        }
        commands
    }

    pub(crate) fn npc_environment_orders(&self) -> Vec<Command> {
        let mut rng = crate::rng::Rng::new(0);
        self.unit_reward_options()
            .into_iter()
            .flat_map(|family| family.choices.representative_commands(&mut rng))
            .collect()
    }

    pub(crate) fn npc_diplomatic_scopes(
        &self,
    ) -> impl Iterator<Item = crate::diplomacy::DecisionScope> + '_ {
        let stock = self.rules.id == crate::content::STOCK_RULESET_ID;
        self.diplomatic_scopes().filter(move |scope| {
            !stock || !matches!(scope, crate::diplomacy::DecisionScope::QuestRecipient(_))
        })
    }

    pub(crate) fn npc_quest_orders(&self) -> Vec<Command> {
        self.npc_diplomatic_scopes()
            .filter_map(|scope| match scope {
                crate::diplomacy::DecisionScope::QuestRecipient(target) => Some(target),
                _ => None,
            })
            .flat_map(|target| self.diplomatic_quest_options(target))
            .filter(|family| !matches!(family.availability, Availability::Unconfirmed { .. }))
            .flat_map(|family| match family.choices {
                crate::action_space::ActionFamily::Diplomacy(commands) => commands,
                _ => unreachable!("quest options are finite diplomacy commands"),
            })
            .map(|order| Command::System(SystemCommand::Diplomacy(order)))
            .collect()
    }

    pub(crate) fn npc_unit_order_options(
        &self,
        unit: UnitId,
    ) -> impl Iterator<Item = Command> + '_ {
        let Some(owned) = self
            .owned_unit(unit)
            .filter(|_| self.can_offer_unit_orders())
        else {
            return None.into_iter().flatten();
        };
        Some(unit_orders::choices(unit, owned).filter(move |command| {
            unit_orders::Orders::new(self.rules, self.game, self.actor, self.player)
                .allows_with_units(unit, command, |plot| {
                    self.owned_units()
                        .filter(move |(_, own)| own.plot == plot)
                        .map(|(_, own)| own)
                        .chain(
                            self.npc_sightings()
                                .current_units_at(plot)
                                .filter_map(|(id, _)| self.game.units.get(id)),
                        )
                })
        }))
        .into_iter()
        .flatten()
    }

    fn npc_sightings(&self) -> &PlayerEntityKnowledge {
        if self.has_published_sightings()
            && let Some(known) = self.entity_knowledge()
        {
            return known;
        }
        self.local_npc_sightings.get_or_init(|| {
            PlayerEntityKnowledge::local(self.rules, self.game, self.actor).expect("known actor")
        })
    }

    pub(crate) fn npc_policy_facts(&self) -> crate::npc::PolicyFacts<'_> {
        crate::npc::PolicyFacts::borrowed(
            self.rules,
            self.game,
            self.actor,
            self.player,
            Some(self.npc_sightings()),
        )
    }

    pub(crate) fn npc_attack_options(&self, attacker: UnitId) -> Vec<Family> {
        crate::tactics::attack_options_with_entities(
            self.rules,
            self.game,
            self.actor,
            attacker,
            self.npc_sightings(),
        )
    }

    pub(crate) fn npc_strike_options(&self, site: FortifiedSiteId) -> Vec<TacticalTarget> {
        self.npc_local_tactics()
            .map_or_else(Vec::new, |choices| choices.strike_options(site))
    }

    pub(crate) fn npc_capture_options(&self, unit: UnitId) -> Vec<TacticalTarget> {
        self.npc_local_tactics()
            .map_or_else(Vec::new, |choices| choices.capture_options(unit))
    }

    fn npc_local_tactics(&self) -> Option<LocalTactics<'_>> {
        LocalTactics::with_entities(self.rules, self.game, self.actor, self.npc_sightings())
    }

    pub(crate) fn npc_has_civilian_capture_contacts(&self) -> bool {
        self.npc_has_hostile_contact(|kind| {
            crate::tactics::capturable_civilian_kind(self.rules, kind)
        })
    }

    pub(crate) fn npc_has_defensive_strike_contacts(&self) -> bool {
        self.npc_has_hostile_contact(|kind| crate::tactics::military_kind(self.rules, kind))
    }

    fn npc_has_hostile_contact(&self, kind_matches: impl Fn(&str) -> bool) -> bool {
        self.npc_sightings()
            .units
            .current_entries()
            .any(|(_, unit)| {
                kind_matches(&unit.kind) && crate::query::at_war(self.game, self.actor, unit.owner)
            })
    }

    pub(crate) fn npc_attack_owner_disclosed(&self, target: AttackTarget) -> bool {
        let known = self.npc_sightings();
        let owner = match target {
            AttackTarget::Unit(id) => known.units.current(id).map(|unit| unit.owner),
            AttackTarget::City(id) => known.cities.current(id).map(|city| city.owner),
            AttackTarget::District(id) => {
                known.districts.current(id).map(|district| district.owner)
            }
        };
        owner.is_some_and(|owner| self.npc_disclosed_owner(owner))
    }

    // Tactical choices disclose access through visible borders and
    // occupants as well as established contacts.
    fn npc_disclosed_owner(&self, owner: PlayerId) -> bool {
        self.player.met.contains(&owner)
            || self
                .npc_sightings()
                .units
                .current_entries()
                .any(|(_, unit)| unit.owner == owner && self.is_visible(unit.plot))
            || self
                .npc_sightings()
                .cities
                .current_entries()
                .any(|(_, city)| city.owner == owner && self.is_visible(city.plot))
            || self.player.visible.iter().any(|&plot| {
                self.known_plot(plot)
                    .is_some_and(|tile| tile.owner == Some(owner))
            })
            || crate::query::great_person_occupants(self.game, |plot| self.is_visible(plot))
                .any(|person| person.owner == owner)
    }
}

fn is_city_economy(command: &Command) -> bool {
    matches!(command, Command::System(SystemCommand::CityEconomy(_)))
}
