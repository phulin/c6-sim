//! Tactical orders derived from an owned unit and its disclosed surroundings.
use super::{local_actions::TacticalAvailability, *};
use crate::{
    action_space::{ActionFamily, Availability, Family},
    trade::{self, RouteDomain, TradeRoute},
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
            return false;
        }
        if crate::civilization::complete::can_coastal_raid(self.rules, self.game, id)
            || unit.kind == "military_engineer" && !unit.embarked
            || def.class == UnitClass::GiantDeathRobot
                && self.player.technologies.contains("cybernetics")
            || def.can_paradrop && def.domain == Domain::Land && !unit.embarked
        {
            return true;
        }
        if self.tile(unit.plot).is_some_and(|tile| {
            self.repair_allowed(unit, tile, &PillageTarget::Improvement)
                || self.repair_allowed(unit, tile, &PillageTarget::Route)
                || self.direct_target_allowed(unit, tile, &PillageTarget::Route)
                || self.direct_target_allowed(unit, tile, &PillageTarget::Improvement)
                || pillage::direct_pillager(self.rules, unit)
                    && tile.district.is_some()
                    && self.tile_hostile(unit.plot, tile)
        }) {
            return true;
        }
        if def.domain != Domain::Air
            && def.class != UnitClass::GiantDeathRobot
            && military(self.rules, unit)
            && formation_limit(
                self.rules,
                self.game,
                self.player,
                id,
                def.domain == Domain::Sea,
            ) > formation(self.game, id)
            && self
                .game
                .board
                .neighbors(unit.plot)
                .into_iter()
                .any(|plot| {
                    self.owned_at(plot)
                        .iter()
                        .any(|&peer| self.can_form(id, unit, peer))
                })
        {
            return true;
        }
        trade::can_plunder_with(self.rules, self.actor, unit) && self.has_trade_contact(unit.plot)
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
        let coastal = crate::civilization::complete::can_coastal_raid(self.rules, self.game, id);
        let adjacent = if coastal {
            self.game.board.neighbors(unit.plot)
        } else {
            Vec::new()
        };
        for &plot in &adjacent {
            self.coastal(id, plot, &mut options);
        }
        options.after_capture.extend(
            self.jump_targets(id, unit)
                .into_iter()
                .map(|to| Command::Jump { unit: id, to }),
        );
        if trade::can_plunder_with(self.rules, self.actor, unit)
            && std::iter::once(unit.plot)
                .chain(adjacent.iter().copied())
                .any(|plot| self.has_trade_contact(plot))
        {
            options.after_capture.extend(
                self.game
                    .trade_routes
                    .iter()
                    .filter(|(_, route)| self.plunder_reaches(unit, &adjacent, route))
                    .map(|(route, _)| Command::PlunderTradeRoute { unit: id, route }),
            );
        }
        options
    }

    pub(crate) fn allows(&self, order: &Command) -> bool {
        match *order {
            Command::Pillage { unit, ref target } => self.ready(unit).is_some_and(|state| {
                self.tile(state.plot)
                    .is_some_and(|tile| self.direct_target_allowed(state, tile, target))
            }),
            Command::Repair { unit, ref target } => self.ready(unit).is_some_and(|state| {
                self.tile(state.plot)
                    .is_some_and(|tile| self.repair_allowed(state, tile, target))
            }),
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
            Command::PlunderTradeRoute { unit, route } => self.ready(unit).is_some_and(|state| {
                trade::can_plunder_with(self.rules, self.actor, state)
                    && self.game.trade_routes.get(route).is_some_and(|route| {
                        let adjacent = if crate::civilization::complete::can_coastal_raid(
                            self.rules, self.game, unit,
                        ) {
                            self.game.board.neighbors(state.plot)
                        } else {
                            Vec::new()
                        };
                        self.plunder_reaches(state, &adjacent, route)
                    })
            }),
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
            Command::FormFormation { unit, other } => self
                .ready(unit)
                .is_some_and(|state| self.can_form(unit, state, other)),
            Command::Engineer { unit, ref work } => self
                .ready(unit)
                .is_some_and(|state| self.engineer_orders(unit, state).contains(work)),
            Command::Jump { unit, to } => self
                .ready(unit)
                .is_some_and(|state| self.jump_targets(unit, state).contains(&to)),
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
        let def = &self.rules.units[unit.kind.as_str()];
        if def.domain == Domain::Air
            || def.class == UnitClass::GiantDeathRobot
            || !military(self.rules, unit)
            || formation_limit(
                self.rules,
                self.game,
                self.player,
                id,
                def.domain == Domain::Sea,
            ) <= formation(self.game, id)
        {
            return;
        }
        let mut peers: Vec<_> = std::iter::once(unit.plot)
            .chain(self.game.board.neighbors(unit.plot))
            .flat_map(|plot| self.owned_at(plot).iter().copied())
            .filter(|&peer| self.can_form(id, unit, peer))
            .collect();
        peers.sort_unstable();
        out.extend(
            peers
                .into_iter()
                .map(|other| Command::FormFormation { unit: id, other }),
        );
    }

    fn can_form(&self, id: UnitId, unit: &Unit, peer: UnitId) -> bool {
        if id == peer {
            return false;
        }
        let Some(other) = self.owned(peer) else {
            return false;
        };
        if other.kind != unit.kind
            || self
                .game
                .board
                .distance(unit.plot, other.plot)
                .is_none_or(|d| d > 1)
        {
            return false;
        }
        let Some(def) = self.rules.units.get(unit.kind.as_str()) else {
            return false;
        };
        let size = formation(self.game, id) + formation(self.game, peer);
        def.domain != Domain::Air
            && def.class != UnitClass::GiantDeathRobot
            && military(self.rules, unit)
            && size
                <= formation_limit(
                    self.rules,
                    self.game,
                    self.player,
                    id,
                    def.domain == Domain::Sea,
                )
            && size
                <= formation_limit(
                    self.rules,
                    self.game,
                    self.player,
                    peer,
                    def.domain == Domain::Sea,
                )
    }

    fn engineer_orders(&self, id: UnitId, unit: &Unit) -> Vec<EngineerWork> {
        let Some(tile) = self.player.known_plots.get(&unit.plot) else {
            return Vec::new();
        };
        if unit.kind != "military_engineer" || unit.embarked {
            return Vec::new();
        }
        let worker = |plot| self.player.known_plots.get(&plot);
        let mut work = engineer_scopes::site_work(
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
        );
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

    fn jump_targets(&self, id: UnitId, unit: &Unit) -> BTreeSet<PlotId> {
        if !self.player.technologies.contains("cybernetics")
            || !self
                .rules
                .units
                .get(unit.kind.as_str())
                .is_some_and(|def| def.class == UnitClass::GiantDeathRobot)
        {
            return BTreeSet::new();
        }
        let Some(capabilities) = crate::query::movement_capabilities(self.rules, self.game, id)
        else {
            return BTreeSet::new();
        };
        let mut targets = jump_targets(self.game.board.geometry(), unit.plot, |plot| {
            self.player.known_plots.get(&plot)
        });
        targets.retain(|plot| {
            self.player
                .known_plots
                .get(plot)
                .is_some_and(|tile| crate::query::terrain_entry_allowed(&capabilities, tile))
        });
        targets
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
                        embarked: unit.embarked,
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
                                embarked: unit.embarked,
                            },
                        )
                    }),
            )
    }

    fn tile(&self, plot: PlotId) -> Option<&'a Plot> {
        self.player.known_plots.get(&plot)
    }

    fn repair_allowed(&self, unit: &Unit, tile: &Plot, target: &PillageTarget) -> bool {
        unit.charges > 0
            && crate::engine::workers::capabilities(self.rules, unit).repair
            && match target {
                PillageTarget::Improvement => {
                    (tile.owner == Some(self.actor)
                        || pillage::neutral_engineer_infrastructure(tile))
                        && crate::engine::workers::improvement_repair_available(
                            tile,
                            self.visible(unit.plot)
                                && crate::environment::drought_at(self.game, unit.plot),
                        )
                }
                PillageTarget::Route => tile.owner == Some(self.actor) && tile.route_is_pillaged(),
                _ => false,
            }
    }

    fn direct_target_allowed(&self, unit: &Unit, tile: &Plot, target: &PillageTarget) -> bool {
        pillage::direct_pillager(self.rules, unit)
            && match target {
                PillageTarget::Route => tile.operational_route().exists(),
                PillageTarget::Improvement => {
                    (self.tile_hostile(unit.plot, tile)
                        || pillage::neutral_engineer_infrastructure(tile))
                        && pillage::improvement_target_allowed(self.rules, tile)
                }
                PillageTarget::District | PillageTarget::Building(_) => {
                    self.tile_hostile(unit.plot, tile)
                        && self.district_inventory(unit.plot, tile).is_some_and(
                            |(district, buildings)| {
                                self.district_target(district, buildings, target)
                            },
                        )
                }
                _ => false,
            }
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
        if !pillage::direct_pillager(self.rules, unit) {
            return;
        }
        for target in [PillageTarget::Route, PillageTarget::Improvement] {
            if self.direct_target_allowed(unit, tile, &target) {
                options
                    .before_capture
                    .push(Command::Pillage { unit: id, target });
            }
        }
        if self.tile_hostile(unit.plot, tile) {
            options.known.extend(
                self.district_targets(unit.plot, tile)
                    .map(|target| Command::Pillage { unit: id, target }),
            );
        }
    }

    fn coastal_tile(&self, plot: PlotId) -> Option<&'a Plot> {
        self.tile(plot)
            .filter(|tile| self.visible(plot) && coastal::land_target(tile))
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
            PillageTarget::Route => false,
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

    fn has_trade_contact(&self, plot: PlotId) -> bool {
        self.visible(plot)
            && self
                .contacts(plot)
                .any(|(_, unit)| trade::is_trader(unit.kind) && self.contact_at_war(unit.owner))
    }

    fn plunder_reaches(&self, unit: &Unit, adjacent: &[PlotId], route: &TradeRoute) -> bool {
        let (plot, contact) = if let Some(sightings) = self.sightings {
            let Some(trader) = sightings.units.current(route.trader) else {
                return false;
            };
            (
                trader.plot,
                Contact {
                    owner: trader.owner,
                    kind: &trader.kind,
                    embarked: trader.embarked,
                },
            )
        } else {
            let Some(trader) = self.game.units.get(route.trader).filter(|trader| {
                (trader.plot == unit.plot || adjacent.contains(&trader.plot))
                    && self.visible(trader.plot)
                    && visibility::unit_visible(self.rules, self.game, self.actor, route.trader)
            }) else {
                return false;
            };
            (
                trader.plot,
                Contact {
                    owner: trader.owner,
                    kind: &trader.kind,
                    embarked: trader.embarked,
                },
            )
        };
        let coastal = adjacent.contains(&plot);
        if !self.visible(plot) || unit.plot != plot && !coastal {
            return false;
        }
        if !(if contact.owner == route.owner {
            self.contact_at_war(route.owner)
        } else {
            self.disclosed_war(route.owner)
        }) {
            return false;
        }
        let deck = crate::bridges::disclosed_deck(
            self.rules,
            self.player.known_plots.get(&plot),
            self.game.world.wonder_sites.get(&plot),
        );
        trade::plunder_reaches(
            self.rules,
            unit,
            plot,
            RouteDomain::from_sea(contact.embarked),
            deck,
            coastal,
        )
    }
}

#[derive(Clone, Copy)]
struct Contact<'a> {
    owner: PlayerId,
    kind: &'a str,
    embarked: bool,
}
