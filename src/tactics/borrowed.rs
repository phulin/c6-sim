//! Tactical orders derived from an owned unit and its disclosed surroundings.
use super::{local_actions::TacticalAvailability, *};
use crate::{
    action_space::{ActionFamily, Availability, Family},
    trade,
    visibility::{self, intelligence::PlayerEntityKnowledge},
};
use std::cell::OnceCell;

pub(crate) struct Orders<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    sightings: Option<&'a PlayerEntityKnowledge>,
    owned_by_plot: OnceCell<BTreeMap<PlotId, Vec<UnitId>>>,
}

#[derive(Default)]
pub(crate) struct UnitOptions {
    pub(crate) known: Vec<Command>,
    pub(crate) escort_count: usize,
    pub(crate) paradrop: Vec<Command>,
    pub(crate) before_capture: Vec<Command>,
    pub(crate) after_capture: Vec<Command>,
}

impl UnitOptions {
    pub(crate) fn commands(self) -> impl Iterator<Item = Command> {
        self.known
            .into_iter()
            .chain(self.paradrop)
            .chain(self.before_capture)
            .chain(self.after_capture)
    }

    pub(crate) fn families(self) -> Vec<Family> {
        let Self {
            known,
            mut paradrop,
            before_capture,
            after_capture,
            ..
        } = self;
        paradrop.extend(before_capture);
        paradrop.extend(after_capture);
        [
            (known, None),
            (paradrop, Some(TacticalAvailability::Conditional)),
        ]
        .into_iter()
        .filter(|(commands, _)| !commands.is_empty())
        .map(|(commands, availability)| family(commands, availability))
        .collect()
    }
}

pub(crate) fn family(commands: Vec<Command>, availability: Option<TacticalAvailability>) -> Family {
    Family {
        availability: availability.map_or(Availability::Known, TacticalAvailability::advertised),
        resolves: Vec::new(),
        choices: ActionFamily::Tactics(commands),
    }
}

impl<'a> Orders<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        published: bool,
    ) -> Self {
        Self {
            rules,
            game,
            actor,
            player,
            sightings: published
                .then(|| game.systems.entity_knowledge.for_player(actor))
                .flatten(),
            owned_by_plot: OnceCell::new(),
        }
    }

    /// Owned scopes which may have a tactical order at this decision.
    pub(crate) fn scopes(&self) -> Vec<UnitId> {
        let mut units: Vec<_> = self
            .player
            .units
            .iter()
            .copied()
            .filter(|&id| self.may_offer(id))
            .collect();
        units.sort_unstable();
        units
    }

    fn may_offer(&self, id: UnitId) -> bool {
        let Some(unit) = self.owned(id) else {
            return false;
        };
        let Some(def) = self.rules.units.get(unit.kind.as_str()) else {
            return false;
        };
        if is_escorted(self.game, id) || self.owned_at(unit.plot).iter().any(|&peer| peer != id) {
            return true;
        }
        if unit.movement.is_empty() {
            return self.stock_raid(id).is_some();
        }
        if crate::civilization::complete::can_coastal_raid(self.rules, self.game, id)
            || unit.kind == "military_engineer"
                && (self.rules.id == crate::content::STOCK_RULESET_ID || !unit.embarked)
            || def.class == UnitClass::GiantDeathRobot
                && self.player.technologies.contains("cybernetics")
            || def.can_paradrop
                && def.domain == Domain::Land
                && (self.rules.id == crate::content::STOCK_RULESET_ID || !unit.embarked)
        {
            return true;
        }
        if self.tile(unit.plot).is_some_and(|tile| {
            self.repair_allowed(unit, tile, &PillageTarget::Improvement)
                || self.repair_allowed(unit, tile, &PillageTarget::Route)
                || self.direct_targets(id, unit, tile).next().is_some()
        }) {
            return true;
        }
        if self.formation_peers(id, unit).next().is_some() {
            return true;
        }
        self.plunder_contacts(unit).next().is_some()
    }

    pub(crate) fn options(&self, id: UnitId) -> UnitOptions {
        let mut options = UnitOptions::default();
        let Some(unit) = self.owned(id) else {
            return options;
        };
        if !self.rules.units.contains_key(unit.kind.as_str()) {
            return options;
        }
        self.escort_options(id, unit, &mut options.known);
        options.escort_count = options.known.len();
        if unit.movement.is_empty() {
            self.stock_coastal(id, unit.plot, &mut options);
            return options;
        }
        options.paradrop = paradrop::borrowed_options(
            self.rules,
            self.game,
            self.actor,
            self.player,
            self.sightings,
            id,
            unit,
        );
        self.infrastructure(id, unit, &mut options);
        options.before_capture.extend(
            self.engineer_orders(id, unit)
                .into_iter()
                .map(|work| Command::Engineer { unit: id, work }),
        );
        self.formation_options(id, unit, &mut options.known);
        if self.rules.id == crate::content::STOCK_RULESET_ID {
            self.stock_coastal(id, unit.plot, &mut options);
        } else if crate::civilization::complete::can_coastal_raid(self.rules, self.game, id) {
            for plot in self.game.board.neighbors(unit.plot) {
                self.coastal(id, plot, &mut options);
            }
        }
        options.after_capture.extend(
            self.jump_targets(id, unit)
                .into_iter()
                .map(|to| Command::Jump { unit: id, to }),
        );
        if let Some(route) = self.plunder_contacts(unit).next() {
            options
                .after_capture
                .push(Command::PlunderTradeRoute { unit: id, route });
        }
        options
    }

    pub(crate) fn allows(&self, order: &Command) -> bool {
        match *order {
            Command::Pillage { unit, ref target } => self.ready(unit).is_some_and(|state| {
                self.tile(state.plot).is_some_and(|tile| {
                    self.direct_targets(unit, state, tile).any(|t| t == *target)
                })
            }),
            Command::Repair { unit, ref target } => self.ready(unit).is_some_and(|state| {
                self.tile(state.plot)
                    .is_some_and(|tile| self.repair_allowed(state, tile, target))
            }),
            Command::CoastalRaid {
                unit,
                plot,
                ref target,
            } if self.rules.id == crate::content::STOCK_RULESET_ID => {
                self.stock_raid(unit)
                    .and_then(|raid| self.stock_coastal_target(&raid, plot))
                    .as_ref()
                    == Some(target)
            }
            Command::CoastalRaid {
                unit,
                plot,
                ref target,
            } => self.ready(unit).is_some_and(|state| {
                self.game.board.distance(state.plot, plot) == Some(1)
                    && crate::civilization::complete::can_coastal_raid(self.rules, self.game, unit)
                    && self
                        .coastal_tile(plot)
                        .is_some_and(|tile| self.coastal_target_allowed(plot, tile, target))
            }),
            Command::PlunderTradeRoute { unit, route } => self
                .ready(unit)
                .is_some_and(|state| self.plunder_contacts(state).any(|id| id == route)),
            Command::UnlinkEscort { unit } => self.owned(unit).is_some_and(|unit_state| {
                self.rules.units.contains_key(unit_state.kind.as_str())
                    && is_escorted(self.game, unit)
            }),
            Command::LinkEscort { military, civilian } => {
                self.escort_link(military, civilian).as_ref() == Some(order)
            }
            Command::LinkEscortFrom { unit, target } => {
                self.escort_link(unit, target).as_ref() == Some(order)
            }
            Command::FormFormation { unit, other } => self.can_form(unit, other),
            Command::Engineer { unit, ref work } => self
                .ready(unit)
                .is_some_and(|state| self.engineer_orders(unit, state).contains(work)),
            Command::Jump { unit, to } => self.ready(unit).is_some_and(|state| {
                if self.rules.id == crate::content::STOCK_RULESET_ID {
                    return gdr_upgrade(self.rules, self.game, unit, "cybernetics")
                        && self.stock_jump(unit, state).is_some_and(|jump| {
                            jump.landing(to, PlacementView::Disclosed(self.sightings))
                                .is_some()
                        });
                }
                self.jump_targets(unit, state).contains(&to)
            }),
            Command::Paradrop { unit, to } => paradrop::borrowed_allows(
                self.rules,
                self.game,
                self.actor,
                self.player,
                self.sightings,
                unit,
                to,
            ),
            Command::CaptureCivilian { .. }
            | Command::CityRangedAttack { .. }
            | Command::DistrictRangedAttack { .. }
            | Command::Promote { .. } => false,
        }
    }

    fn owned(&self, id: UnitId) -> Option<&'a Unit> {
        self.game
            .units
            .get(id)
            .filter(|unit| unit.owner == self.actor && unit.hp > 0)
    }

    fn ready(&self, id: UnitId) -> Option<&'a Unit> {
        self.owned(id).filter(|unit| {
            !unit.movement.is_empty() && self.rules.units.contains_key(unit.kind.as_str())
        })
    }

    fn escort_options(&self, id: UnitId, unit: &Unit, out: &mut Vec<Command>) {
        if is_escorted(self.game, id) {
            out.push(Command::UnlinkEscort { unit: id });
        }
        out.extend(
            self.owned_at(unit.plot)
                .iter()
                .copied()
                .filter(|&peer| peer != id)
                .filter_map(|peer| self.escort_link(id, peer)),
        );
    }

    fn owned_at(&self, plot: PlotId) -> &[UnitId] {
        self.owned_by_plot
            .get_or_init(|| {
                let mut index: BTreeMap<_, Vec<_>> = BTreeMap::new();
                for &id in &self.player.units {
                    if let Some(unit) = self.owned(id) {
                        index.entry(unit.plot).or_default().push(id);
                    }
                }
                for ids in index.values_mut() {
                    ids.sort_unstable();
                }
                index
            })
            .get(&plot)
            .map_or(&[], Vec::as_slice)
    }

    fn escort_link(&self, id: UnitId, peer: UnitId) -> Option<Command> {
        let link = escorts::Link::prepare(
            self.rules,
            &self.game.systems.tactics.units,
            id,
            peer,
            |member| {
                self.owned(member)
                    .filter(|_| !trade::is_active_trader(self.game, member))
            },
        )?;
        Some(if link.matches_legacy(id, peer) {
            Command::LinkEscort {
                military: id,
                civilian: peer,
            }
        } else {
            Command::LinkEscortFrom {
                unit: id,
                target: peer,
            }
        })
    }

    fn formation_options(&self, id: UnitId, unit: &Unit, out: &mut Vec<Command>) {
        let mut peers: Vec<_> = self.formation_peers(id, unit).collect();
        peers.sort_unstable();
        out.extend(
            peers
                .into_iter()
                .map(|other| Command::FormFormation { unit: id, other }),
        );
    }

    fn formation_peers(&self, id: UnitId, unit: &Unit) -> impl Iterator<Item = UnitId> + '_ {
        let plot = unit.plot;
        (self.rules.id != crate::content::STOCK_RULESET_ID)
            .then_some(plot)
            .into_iter()
            .chain(self.game.board.neighbors(plot))
            .flat_map(|plot| self.owned_at(plot).iter().copied())
            .filter(move |&peer| self.can_form(id, peer))
    }

    fn can_form(&self, id: UnitId, peer: UnitId) -> bool {
        FormationPlan::prepare(self.rules, self.game, self.actor, self.player, id, peer).is_some()
    }

    fn engineer_orders(&self, id: UnitId, unit: &Unit) -> Vec<EngineerWork> {
        let Some(tile) = self.player.known_plots.get(&unit.plot) else {
            return Vec::new();
        };
        if unit.kind != "military_engineer" {
            return Vec::new();
        }
        let stock = self.rules.id == crate::content::STOCK_RULESET_ID;
        let mut work = Vec::new();
        if stock {
            let owner = tile
                .owner
                .filter(|&id| {
                    self.visible(unit.plot) || id == self.actor || self.player.met.contains(&id)
                })
                .and_then(|id| self.game.players.get(id));
            work.extend(engineers::stock_route_order(
                self.rules,
                self.player,
                unit,
                tile,
                owner,
            ));
        }
        if unit.embarked {
            return work;
        }
        let worker = |plot| self.player.known_plots.get(&plot);
        work.extend(engineer_scopes::site_work(
            stock,
            self.player,
            unit,
            tile,
            &self.game.board.neighbors(unit.plot),
            worker,
            || {
                self.visible(unit.plot)
                    && !trade::is_active_trader(self.game, id)
                    && crate::engine::workers::unrestricted(self.game, unit.plot)
            },
        ));
        if unit.charges == 0 {
            return work;
        }
        let mut contributions: Vec<_> = self
            .player
            .cities
            .iter()
            .filter_map(|&id| {
                let city = self
                    .game
                    .cities
                    .get(id)
                    .filter(|city| city.owner == self.actor)?;
                let production = city.production.as_ref()?;
                (city.territory.contains(&unit.plot)
                    && engineers::contribution_site(self.rules, production, |plot| {
                        self.game.board.distance(unit.plot, plot)
                    })
                    && !engineer_scopes::contribution_already_funded(
                        id,
                        city,
                        production,
                        crate::environment::speed_percent(self.game),
                        |plot| {
                            if !self.visible(plot) {
                                return None;
                            }
                            let district = self.player.known_plots.get(&plot)?.district?;
                            if !city.districts.contains(&district) {
                                return None;
                            }
                            self.game.districts.get(district)
                        },
                    ))
                .then_some(id)
            })
            .collect();
        contributions.sort_unstable();
        work.extend(
            contributions
                .into_iter()
                .map(|city| EngineerWork::Contribute { city }),
        );
        work
    }

    fn jump_targets(&self, id: UnitId, unit: &'a Unit) -> BTreeSet<PlotId> {
        if !gdr_upgrade(self.rules, self.game, id, "cybernetics") {
            return BTreeSet::new();
        }
        if self.rules.id != crate::content::STOCK_RULESET_ID {
            let Some(capabilities) = crate::query::movement_capabilities(self.rules, self.game, id)
            else {
                return BTreeSet::new();
            };
            return authored_jump_destinations(self.game.board.geometry(), unit.plot, |plot| {
                self.tile(plot)
            })
            .filter(|&plot| {
                self.tile(plot)
                    .is_some_and(|tile| crate::query::terrain_entry_allowed(&capabilities, tile))
            })
            .collect();
        }
        let Some(jump) = self.stock_jump(id, unit) else {
            return BTreeSet::new();
        };
        let board = &self.game.board;
        let mut targets = BTreeSet::new();
        observation::attack_discovery::visit_plot_ranges(
            board.width,
            board.height,
            board.wrap_x,
            unit.plot,
            GIANT_DEATH_ROBOT_JUMP_RANGE,
            |first, last| {
                targets.extend(
                    self.player
                        .visible
                        .range(first..=last)
                        .copied()
                        .filter(|&plot| {
                            jump.landing(plot, PlacementView::Disclosed(self.sightings))
                                .is_some()
                        }),
                );
            },
        );
        targets
    }

    fn stock_jump(&self, id: UnitId, unit: &'a Unit) -> Option<StockJump<'a>> {
        let facts = Facts {
            game: self.game,
            actor: self.actor,
            player: self.player,
        };
        StockJump::ready(
            self.rules,
            facts,
            id,
            unit,
            PlacementView::Disclosed(self.sightings),
        )
    }

    fn visible(&self, plot: PlotId) -> bool {
        self.player.visible.contains(&plot)
    }

    fn contact_at_war(&self, owner: PlayerId) -> bool {
        self.game.players.contains(owner) && crate::query::at_war(self.game, self.actor, owner)
    }

    fn disclosed_war(&self, owner: PlayerId) -> bool {
        self.contact_at_war(owner)
            && (self.player.met.contains(&owner)
                || self.player.visible.iter().any(|plot| {
                    self.player
                        .known_plots
                        .get(plot)
                        .is_some_and(|tile| tile.owner == Some(owner))
                })
                || self
                    .game
                    .cities
                    .iter()
                    .any(|(_, city)| city.owner == owner && self.visible(city.plot))
                || crate::query::great_person_occupants(self.game, |plot| self.visible(plot))
                    .any(|person| person.owner == owner)
                || if let Some(sightings) = self.sightings {
                    sightings
                        .units
                        .current_entries()
                        .any(|(_, unit)| unit.owner == owner && self.visible(unit.plot))
                } else {
                    self.game.units.iter().any(|(id, unit)| {
                        unit.owner == owner
                            && visibility::unit_visible(self.rules, self.game, self.actor, id)
                    })
                })
    }

    fn tile_hostile(&self, plot: PlotId, tile: &Plot) -> bool {
        pillage::hostile_tile(tile, |owner| {
            if self.visible(plot) {
                self.contact_at_war(owner)
            } else {
                self.disclosed_war(owner)
            }
        })
    }

    fn contacts(&self, plot: PlotId) -> impl Iterator<Item = (UnitId, Contact<'a>)> + '_ {
        self.sightings
            .into_iter()
            .flat_map(move |sightings| sightings.current_units_at(plot))
            .map(|(id, unit)| {
                (
                    id,
                    Contact {
                        owner: unit.owner,
                        kind: &unit.kind,
                    },
                )
            })
            .chain(
                self.sightings
                    .is_none()
                    .then(|| self.game.units.iter())
                    .into_iter()
                    .flatten()
                    .filter(move |&(id, unit)| {
                        unit.plot == plot
                            && visibility::unit_visible(self.rules, self.game, self.actor, id)
                    })
                    .map(|(id, unit)| {
                        (
                            id,
                            Contact {
                                owner: unit.owner,
                                kind: &unit.kind,
                            },
                        )
                    }),
            )
    }

    fn tile(&self, plot: PlotId) -> Option<&'a Plot> {
        self.player.known_plots.get(&plot)
    }

    fn repair_allowed(&self, unit: &Unit, tile: &Plot, target: &PillageTarget) -> bool {
        self.visible(unit.plot)
            && pillage::repair_allowed(self.rules, self.game, self.actor, unit, tile, target)
    }

    fn direct_targets(
        &self,
        id: UnitId,
        unit: &Unit,
        tile: &Plot,
    ) -> impl Iterator<Item = PillageTarget> + use<> {
        let (route, ordinary) = if self.visible(unit.plot)
            && (tile.road.exists() || tile.improvement.is_some() || tile.district.is_some())
            && pillage::direct_pillage_cost(self.rules, self.game, id, unit, tile, |owner| {
                self.contact_at_war(owner)
            })
            .is_some()
        {
            (
                pillage::direct_route_allowed(tile).then_some(PillageTarget::Route),
                pillage::direct_tile_target(self.rules, self.game, unit.plot, tile)
                    .map(|(target, _)| target),
            )
        } else {
            (None, None)
        };
        route.into_iter().chain(ordinary)
    }

    fn infrastructure(&self, id: UnitId, unit: &Unit, options: &mut UnitOptions) {
        let Some(tile) = self.tile(unit.plot) else {
            return;
        };
        for target in [PillageTarget::Improvement, PillageTarget::Route] {
            if self.repair_allowed(unit, tile, &target) {
                options.known.push(Command::Repair { unit: id, target });
            }
        }
        options.known.extend(
            self.direct_targets(id, unit, tile)
                .map(|target| Command::Pillage { unit: id, target }),
        );
    }

    fn coastal_tile(&self, plot: PlotId) -> Option<&'a Plot> {
        self.tile(plot)
            .filter(|tile| self.visible(plot) && coastal::land_target(tile))
    }

    fn stock_raid(&self, id: UnitId) -> Option<coastal::StockRaid<'a>> {
        (self.rules.id == crate::content::STOCK_RULESET_ID)
            .then(|| coastal::StockRaid::ready(self.rules, self.game, self.actor, id))
            .flatten()
    }

    fn stock_coastal_target(
        &self,
        raid: &coastal::StockRaid<'a>,
        plot: PlotId,
    ) -> Option<PillageTarget> {
        // Standalone Great People follow plot sight. Physical units also require
        // a current, matching contact when using published sightings.
        let tile = self.coastal_tile(plot)?;
        raid.target(plot, tile, |id, unit| {
            unit.owner == self.actor
                || self.sightings.map_or_else(
                    || visibility::unit_visible(self.rules, self.game, self.actor, id),
                    |sightings| {
                        sightings.units.current(id).is_some_and(|contact| {
                            contact.plot == plot
                                && contact.owner == unit.owner
                                && contact.kind == unit.kind
                        })
                    },
                )
        })
    }

    fn stock_coastal(&self, unit: UnitId, source: PlotId, options: &mut UnitOptions) {
        let Some(raid) = self.stock_raid(unit) else {
            return;
        };
        for plot in self.game.board.neighbors(source) {
            let Some(target) = self.stock_coastal_target(&raid, plot) else {
                continue;
            };
            let orders = if matches!(target, PillageTarget::District | PillageTarget::Building(_)) {
                &mut options.known
            } else {
                &mut options.after_capture
            };
            orders.push(Command::CoastalRaid { unit, plot, target });
        }
    }

    fn coastal_target_allowed(&self, plot: PlotId, tile: &Plot, target: &PillageTarget) -> bool {
        match target {
            PillageTarget::Outpost => {
                self.player.kind != PlayerKind::Barbarian
                    && self.game.world.camps.contains_key(&plot)
            }
            PillageTarget::TribalVillage => {
                self.player.kind == PlayerKind::Major
                    && self.game.systems.npc.villages.contains(&plot)
            }
            PillageTarget::Improvement => {
                self.tile_hostile(plot, tile)
                    && pillage::improvement_target_allowed(self.rules, tile)
            }
            PillageTarget::Civilian(id) => self
                .contacts(plot)
                .any(|(other, unit)| other == *id && self.coastal_civilian(unit)),
            PillageTarget::District | PillageTarget::Building(_) => {
                self.coastal_inventory_granted(plot, tile)
                    && self
                        .district_inventory(plot, tile)
                        .is_some_and(|(district, buildings)| {
                            self.district_target(district, buildings, target)
                        })
            }
            PillageTarget::Route | PillageTarget::GreatPerson(_) => false,
        }
    }

    fn coastal_civilian(&self, unit: Contact<'_>) -> bool {
        self.contact_at_war(unit.owner) && capturable_civilian_kind(self.rules, unit.kind)
    }

    fn coastal_inventory_granted(&self, plot: PlotId, tile: &Plot) -> bool {
        self.tile_hostile(plot, tile) && self.game.board.get(plot).is_some_and(coastal::land_target)
    }

    fn coastal(&self, id: UnitId, plot: PlotId, options: &mut UnitOptions) {
        let Some(tile) = self.coastal_tile(plot) else {
            return;
        };
        let raid = |target| Command::CoastalRaid {
            unit: id,
            plot,
            target,
        };
        for target in [
            PillageTarget::Outpost,
            PillageTarget::TribalVillage,
            PillageTarget::Improvement,
        ] {
            if self.coastal_target_allowed(plot, tile, &target) {
                options.after_capture.push(raid(target));
            }
        }
        if self.coastal_inventory_granted(plot, tile) {
            options
                .known
                .extend(self.district_targets(plot, tile).map(raid));
        }
        options.after_capture.extend(
            self.contacts(plot)
                .filter(|&(_, unit)| self.coastal_civilian(unit))
                .map(|(target, _)| raid(PillageTarget::Civilian(target))),
        );
    }

    fn district_inventory(
        &self,
        plot: PlotId,
        tile: &Plot,
    ) -> Option<(&'a District, &'a BuildingInventory)> {
        let id = tile.district.filter(|_| self.visible(plot))?;
        let district = self.game.districts.get(id).filter(|d| d.plot == plot)?;
        // The visible plot and the ready local pillager are the disclosure grant.
        let (_, buildings) = pillage::pillage_buildings_on(self.rules, self.game, self.actor, plot)
            .filter(|(actual, _)| *actual == id)?;
        (!self.contacts(plot).any(|(_, unit)| {
            self.contact_at_war(unit.owner) && military_kind(self.rules, unit.kind)
        }))
        .then_some((district, buildings))
    }

    fn district_target(
        &self,
        district: &District,
        buildings: &BuildingInventory,
        target: &PillageTarget,
    ) -> bool {
        pillage::district_target_allowed(
            self.rules,
            &district.kind,
            district.construction,
            district.pillaged,
            buildings.unpillaged().map(String::as_str),
            target,
        )
    }

    fn district_targets(
        &self,
        plot: PlotId,
        tile: &Plot,
    ) -> impl Iterator<Item = PillageTarget> + '_ {
        self.district_inventory(plot, tile)
            .into_iter()
            .flat_map(move |(district, buildings)| {
                std::iter::once(PillageTarget::District)
                    .chain(buildings.unpillaged().cloned().map(PillageTarget::Building))
                    .filter(move |target| self.district_target(district, buildings, target))
            })
    }

    fn plunder_contacts(&self, unit: &Unit) -> impl Iterator<Item = TradeRouteId> + '_ {
        (trade::can_plunder_with(self.rules, self.actor, unit) && self.visible(unit.plot))
            .then(|| self.contacts(unit.plot))
            .into_iter()
            .flatten()
            .filter(|(_, trader)| {
                trade::plunder_contact(self.game, self.actor, trader.owner, trader.kind)
            })
            .filter_map(|(id, trader)| {
                let route = trade::unit_route(self.game, id)?;
                let active = self.game.trade_routes.get(route)?;
                (active.owner == trader.owner).then_some(route)
            })
    }
}

#[derive(Clone, Copy)]
struct Contact<'a> {
    owner: PlayerId,
    kind: &'a str,
}
