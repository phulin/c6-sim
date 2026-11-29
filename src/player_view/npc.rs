use super::*;

pub(crate) struct OpeningProductionChoices {
    pub(crate) tile_production_q8: i64,
    pub(crate) happiness_percent: i32,
    pub(crate) speed_percent: u32,
    pub(crate) known_warriors: u32,
    pub(crate) choices: Vec<(Command, i32)>,
}

impl PlayerView<'_> {
    pub(crate) fn npc_owned_units_at(&self, plot: PlotId) -> impl Iterator<Item = UnitId> + '_ {
        self.game
            .units
            .units_at(plot)
            .filter_map(|(id, unit)| (unit.owner == self.actor).then_some(id))
    }

    pub(crate) fn npc_move_can_tie(
        &self,
        facts: &crate::npc::PolicyFacts<'_>,
        id: UnitId,
        unit: &Unit,
        score: i64,
    ) -> bool {
        if unit.movement.is_empty() {
            return false;
        }
        let (fixed, progress) = facts.movement_score_limits(id, unit.kind);
        if fixed.max(progress + 100) >= score {
            return true;
        }
        // An ordinary step is one hex. A disclosed tunnel exit can be farther,
        // so apply the triangle inequality with the maximum offered distance.
        if progress == 0
            || crate::unit_orders::route_definition(self.rules, unit)
                .is_none_or(|definition| definition.domain != crate::rules::Domain::Land)
        {
            return false;
        }
        let geometry = self.game.board.geometry();
        crate::movement::portals::known_exits(
            self.rules,
            self.game,
            self.actor,
            unit.plot,
            |plot| self.known_plot(plot),
        )
        .iter()
        .any(|&plot| {
            geometry
                .distance(unit.plot, plot)
                .is_some_and(|distance| progress + 100 * i64::from(distance) >= score)
        })
    }

    pub(crate) fn npc_has_remote_moves(&self, id: UnitId) -> bool {
        let Some(unit) = self.owned_unit(id) else {
            return false;
        };
        if crate::unit_orders::route_definition(self.rules, unit)
            .is_none_or(|definition| definition.domain != crate::rules::Domain::Land)
        {
            return false;
        }
        if self
            .game
            .board
            .neighbors_into(unit.plot, &mut [PlotId(0); 6])
            .iter()
            .any(|&neighbor| {
                self.known_plot(neighbor)
                    .is_some_and(crate::movement::portals::legacy_tunnel_plot)
            })
        {
            return true;
        }
        let geometry = self.game.board.geometry();
        crate::movement::portals::known_exits(
            self.rules,
            self.game,
            self.actor,
            unit.plot,
            |plot| self.known_plot(plot),
        )
        .into_iter()
        .any(|plot| {
            geometry
                .distance(unit.plot, plot)
                .is_some_and(|distance| distance > 1)
        })
    }

    pub(crate) fn npc_special_tactical_range(&self, id: UnitId) -> bool {
        self.owned_unit(id)
            .and_then(|unit| self.rules.units.get(unit.kind))
            .is_some_and(|definition| {
                definition.can_paradrop
                    || definition.class == crate::rules::UnitClass::GiantDeathRobot
            })
    }

    pub(crate) fn npc_wander_near_camp_orders(&self) -> impl Iterator<Item = Command> + '_ {
        (self.kind() == PlayerKind::FreeCities)
            .then(|| self.game.units.ids_for_owner_in_slot_order(self.actor))
            .into_iter()
            .flatten()
            .filter_map(|unit| {
                crate::unit_orders::stock_free_city_wander_home(
                    self.rules, self.game, self.actor, unit,
                )
                .map(|_| Command::WanderNearCamp { unit })
            })
    }

    pub(crate) fn npc_spent_free_city_defender(&self, unit: UnitId) -> bool {
        self.kind() == PlayerKind::FreeCities
            && self
                .game
                .systems
                .npc
                .free_city_defenders
                .contains_key(&unit)
            && crate::query::remaining_movement(self.rules, self.game, unit).is_empty()
    }

    pub(crate) fn npc_improvement_order(&self) -> Option<Command> {
        (self.kind() == PlayerKind::CityState)
            .then(|| crate::npc::city_state_improvements::worker_order(self, self.game))
            .flatten()
    }

    pub(crate) fn npc_assigned_builder(&self, unit: UnitId) -> bool {
        self.kind() == PlayerKind::CityState
            && crate::npc::city_state_improvements::assigned_builder(self.game, unit)
    }

    pub(crate) fn npc_free_city_worker(&self, unit: &Unit) -> bool {
        self.kind() == PlayerKind::FreeCities
            && self.rules.units.get(unit.kind).is_some_and(|def| {
                def.class == crate::rules::UnitClass::Civilian
                    && def.domain == crate::rules::Domain::Land
                    && def.can_improve
            })
            && workers::capabilities(self.rules, unit).repair
    }

    pub(crate) fn npc_assigned_city_defender(&self, unit: UnitId) -> bool {
        self.kind() == PlayerKind::CityState
            && self
                .game
                .systems
                .npc
                .city_state_defenses
                .contains_member(unit)
    }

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

    fn npc_founding_capital(&self) -> Option<(CityId, &City)> {
        if self.kind() != PlayerKind::CityState || !self.game.world.start_era.is_ancient() {
            return None;
        }
        let id = self.player.capital?;
        let city = self.owned_city(id)?;
        (city.founder == self.actor && city.founded_turn == self.turn()).then_some((id, city))
    }

    pub(crate) fn npc_opening_production_choices(&self) -> Option<OpeningProductionChoices> {
        use crate::{city_economy, production::ProductionWork, query};

        let (city, state) = self.npc_founding_capital()?;
        let speed_percent = crate::environment::speed_percent(self.game);
        if !self.is_alive()
            || !matches!(self.game.phase, Phase::Decisions)
            || self.difficulty()?.level != crate::setup::GameDifficulty::Prince
            || !matches!(speed_percent, 50 | 67 | 100 | 150 | 300)
            || state.production.is_some()
            || !state.production_bank.queue.is_empty()
            || !state.production_bank.investments.is_empty()
            || state.production_bank.overflow != ProductionWork::ZERO
            || state.production_bank.pending_wonder_salvage != ProductionWork::ZERO
        {
            return None;
        }
        let known_warriors =
            crate::npc::opening_combat::opening_warrior_count(self.game, self.actor)?;

        let tile_production_q8 = std::iter::once(state.plot)
            .chain(city_economy::citizen_tiles(self.rules, self.game, city))
            .map(|plot| {
                let amount =
                    query::worked_plot_yields(self.rules, self.game, city, plot).production;
                ProductionWork::from_stock_source(amount).raw_q8()
            })
            .sum();
        let choices = self
            .npc_production_orders(vec![city], false)
            .into_iter()
            .filter_map(|command| {
                let Command::SetProduction { production, .. } = &command else {
                    return None;
                };
                let cost = query::production_cost_in_city(self.rules, self.game, city, production)?;
                Some((command, cost))
            })
            .collect();
        Some(OpeningProductionChoices {
            tile_production_q8,
            // Stock plans the first order before the Palace grants Amenities.
            happiness_percent: city_economy::HappinessLevel::from_amenities(
                query::amenities_before_palace(self.rules, self.game, city),
            )
            .non_food_yield_percent(),
            speed_percent,
            known_warriors,
            choices,
        })
    }

    pub(crate) fn npc_production_orders(
        &self,
        cities: Vec<CityId>,
        required: bool,
    ) -> Vec<Command> {
        let mut commands = Vec::new();
        self.npc_visit_productions(cities, required, |city, production, append| {
            if append {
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
        });
        commands
    }

    pub(crate) fn npc_visit_productions(
        &self,
        cities: impl IntoIterator<Item = CityId>,
        required: bool,
        mut visit: impl FnMut(CityId, Production, bool),
    ) {
        use crate::npc::city_state_improvements as improvements;
        use ConstructionCategory::{Buildings, Districts, Projects, Repairs, Units, Wonders};

        if self.kind() == PlayerKind::FreeCities {
            return;
        }
        let construction = self.construction();
        let founding_capital = self.npc_founding_capital().map(|(id, _)| id);
        for city in cities {
            let Ok(local) = construction.city(city) else {
                continue;
            };
            let defensive_builds = self.kind() == PlayerKind::CityState
                && improvements::defensive_builds_only(self.rules, self.game, city);
            for category in [Units, Buildings, Projects, Districts, Wonders, Repairs] {
                for (production, choice) in local.candidates(category, ConstructionMethod::Select) {
                    if matches!(choice.availability, Availability::Unconfirmed { .. })
                        || defensive_builds && improvements::is_builder(&production)
                    {
                        continue;
                    }
                    // The ordinary opening chooser leaves Settlers and charged workers
                    // to dedicated AI requests.
                    if founding_capital == Some(city)
                        && let Production::Unit(unit) = &production
                        && self
                            .rules
                            .units
                            .get(unit.kind)
                            .is_some_and(|def| def.can_found || def.charges > 0)
                    {
                        continue;
                    }
                    let append = required && local.selected_item_can_start_as_append(&production);
                    visit(city, production, append);
                }
            }
        }
    }

    pub(crate) fn npc_city_economy_orders(&self, domain: bool) -> Vec<Command> {
        use crate::city_economy::Command as CityOrder;

        let stock_city_state = self.kind() == PlayerKind::CityState;
        // Stock City-States only get tile swaps from these choices.
        if stock_city_state && (!domain || self.player.cities.len() < 2) {
            return Vec::new();
        }
        let mut cities: Vec<_> = self.owned_cities().map(|(city, _)| city).collect();
        cities.sort_unstable();
        let mut commands = Vec::new();
        for choices in cities
            .into_iter()
            .filter_map(|city| self.city_economy_choices(city))
        {
            if domain {
                choices.append_system_options(&mut commands);
            } else {
                commands.extend(choices.primitive_options());
            }
        }
        if stock_city_state {
            commands.retain(|command| {
                !matches!(
                    command,
                    Command::System(SystemCommand::CityEconomy(
                        CityOrder::LockTile { .. }
                            | CityOrder::AssignSpecialists { .. }
                            | CityOrder::ClearSpecialistAssignment { .. }
                    ))
                )
            });
        }
        commands
    }

    #[cfg(test)]
    pub(crate) fn npc_construction_orders(&self) -> Vec<Command> {
        let mut commands = Vec::new();
        self.npc_visit_purchases(|city, item, currency| {
            commands.push(Command::Purchase {
                city,
                item,
                currency,
            });
        });
        commands
    }

    pub(crate) fn npc_visit_purchases(
        &self,
        mut visit: impl FnMut(CityId, Production, crate::engine::Currency),
    ) {
        use ConstructionCategory::{Buildings, Districts, Units};

        if self.player.gold.cents() <= 0 && self.player.faith.hundredths() <= 0 {
            return;
        }
        let mut cities: Vec<_> = self.owned_cities().map(|(city, _)| city).collect();
        if cities.is_empty() {
            return;
        }
        cities.sort_unstable();
        let construction = self.construction();
        let categories = [Units, Buildings, Districts]
            .map(|category| (category, construction.content_for_category(category)));
        for city in cities {
            let Ok(local) = construction.city(city) else {
                continue;
            };
            for (category, content) in &categories {
                for (item, currency) in local.purchase_candidates(*category, content) {
                    visit(city, item, currency);
                }
            }
        }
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
        self.diplomatic_scopes().filter(move |scope| {
            !matches!(scope, crate::diplomacy::DecisionScope::QuestRecipient(_))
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

    pub(crate) fn npc_attention_orders<'a>(
        &'a self,
        unit: UnitId,
        include: impl Fn(&Command) -> bool + 'a,
    ) -> impl Iterator<Item = Command> + 'a {
        unit_orders::Orders::new(self.rules, self.game, self.actor, self.player)
            .npc_attention_options(unit, self.can_offer_unit_orders(), include)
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

    fn npc_has_hostile_contact(&self, kind_matches: impl Fn(UnitKind) -> bool) -> bool {
        self.npc_sightings()
            .units
            .current_entries()
            .any(|(_, unit)| {
                kind_matches(unit.kind) && crate::query::at_war(self.game, self.actor, unit.owner)
            })
    }

    pub(crate) fn npc_attack_owner_disclosed(
        &self,
        attack: Option<(UnitId, AttackMode)>,
        target: AttackTarget,
    ) -> bool {
        let known = self.npc_sightings();
        let owner = match target {
            AttackTarget::Unit(id) => known.units.current(id).map(|unit| unit.owner),
            AttackTarget::City(id) => known.cities.current(id).map(|city| city.owner),
            AttackTarget::District(id) => {
                known.districts.current(id).map(|district| district.owner)
            }
            AttackTarget::Plot(plot) => attack.and_then(|(attacker, mode)| {
                self.npc_policy_facts()
                    .plot_defender(attacker, mode, plot)
                    .map(|defender| defender.owner)
            }),
        };
        owner.is_some_and(|owner| self.npc_disclosed_owner(owner))
    }

    // Tactical choices disclose access through visible borders and
    // occupants as well as established contacts.
    pub(crate) fn npc_disclosed_owner(&self, owner: PlayerId) -> bool {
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
            || self.player.visible.iter().any(|plot| {
                self.known_plot(plot)
                    .is_some_and(|tile| tile.owner == Some(owner))
            })
            || crate::query::great_person_occupants(self.game, |plot| self.is_visible(plot))
                .any(|person| person.owner == owner)
    }
}
