//! Scoped choices and membership for the active player's Air orders.
use super::{decision::Facts, *};
use crate::action_space::{ActionFamily, Availability, Family};
use crate::model::DistrictKind;

/// A single owned unit or missile silo whose Air options can be queried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecisionScope {
    Unit(UnitId),
    MissileSilo(PlotId),
}

#[derive(Clone, Copy)]
pub(super) enum Offer {
    Known,
    Recall,
    Combat,
    Bombing,
    Airlift,
}

impl Offer {
    pub(super) fn family(self, commands: Vec<Command>) -> Option<Family> {
        if commands.is_empty() {
            return None;
        }
        let reason = match self {
            Self::Known => None,
            Self::Recall => Some(
                "Concealed occupants or changes outside current sight may prevent returning to the airbase",
            ),
            Self::Combat => Some(
                "Airbase capacity, interception or diplomatic protection may prevent the order",
            ),
            Self::Bombing => {
                Some("Concealed occupants or interception may abort strategic bombing")
            }
            Self::Airlift => Some(
                "Airlift can spend movement even when a defended landing or concealed obstruction prevents relocation",
            ),
        };
        Some(Family {
            availability: reason.map_or(Availability::Known, |reason| Availability::Conditional {
                reason: reason.into(),
            }),
            resolves: Vec::new(),
            choices: ActionFamily::Air(commands),
        })
    }
}

pub(crate) struct Orders<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    facts: Facts<'a>,
    base_access: BaseAccessIndex<'a>,
    occupied_bases: OnceCell<BTreeMap<Base, usize>>,
}

#[derive(Default)]
struct UnitOptions {
    known: Vec<Command>,
    recalls: Vec<Command>,
    strikes: Vec<Command>,
    launches: Vec<Command>,
    bombing: Vec<Command>,
    airlift: Vec<Command>,
}

impl UnitOptions {
    fn families(mut self) -> impl Iterator<Item = Family> {
        self.strikes.append(&mut self.launches);
        [
            Offer::Known.family(self.known),
            Offer::Recall.family(self.recalls),
            Offer::Combat.family(self.strikes),
            Offer::Bombing.family(self.bombing),
            Offer::Airlift.family(self.airlift),
        ]
        .into_iter()
        .flatten()
    }
}

impl<'a> Orders<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        published: bool,
    ) -> Option<Self> {
        let player = game.players.get(actor).filter(|player| player.alive)?;
        Some(Self {
            rules,
            game,
            actor,
            player,
            facts: Facts::borrowed(game, actor, published)?,
            base_access: BaseAccessIndex::new(rules, game, actor),
            occupied_bases: OnceCell::new(),
        })
    }

    pub(crate) fn scopes(&self) -> Vec<DecisionScope> {
        let has_arsenal = self.arsenal().is_some();
        let has_airlift = self.player.civics.contains("rapid_deployment");
        let mut units: Vec<_> = self
            .player
            .units
            .iter()
            .copied()
            .filter(|&id| {
                let Some(unit) = self.facts.owned_unit(id).filter(|unit| unit.hp > 0) else {
                    return false;
                };
                let aircraft = self.facts.aircraft(id);
                if unit.movement.is_empty() {
                    return aircraft.is_some_and(|aircraft| aircraft.patrol.is_some())
                        || self.stock_aircraft(unit) && unit.attacks_remaining > 0;
                }
                aircraft.is_some()
                    || self.stock_aircraft(unit)
                    || has_arsenal && unit.kind == "nuclear_submarine" && unit.attacks_remaining > 0
                    || self.can_clean_fallout(id)
                    || has_airlift && airlift::land_unit_ready(self.rules, unit)
            })
            .collect();
        units.sort_unstable();
        let mut scopes: Vec<_> = units.into_iter().map(DecisionScope::Unit).collect();
        if has_arsenal {
            scopes.extend(self.player.known_plots.iter().filter_map(|(&plot, tile)| {
                self.silo_known(tile)
                    .then_some(DecisionScope::MissileSilo(plot))
            }));
        }
        scopes
    }

    pub(crate) fn allows(&self, command: &Command) -> bool {
        match *command {
            Command::Airlift {
                unit,
                airport,
                plot,
            } => airlift::allows(self.rules, self.facts, unit, airport, plot),
            Command::Rebase { base, .. } => {
                (rebase::stock(self.rules) || self.known_base_plot(base).is_some())
                    && prepare_flight(self.rules, self.game, self.actor, command).is_ok()
            }
            Command::Patrol { unit, plot } => {
                self.ready_patrol(unit).is_some_and(|(home, range)| {
                    self.patrol_destination(plot) && self.in_range(home, plot, range)
                })
            }
            Command::ReturnToBase { unit } => self.recall_offer(unit).is_some(),
            Command::Pillage { unit, ref target } => {
                pillage::assess(self.rules, self.facts, unit, target).is_ok()
            }
            Command::Strike { unit, target } => {
                combat::StrikeQuery::new(self.rules, self.facts, unit)
                    .is_ok_and(|strikes| strikes.allows(target))
            }
            Command::Launch {
                launcher,
                device,
                plot,
            } => self.launch_origin(launcher).is_some_and(|(from, range)| {
                self.device_available(device)
                    && (self.player.discovered.contains(&plot)
                        || self.player.visible.contains(&plot))
                    && wmd::in_launch_range(self.facts.distance(from, plot), device, range)
            }),
            Command::CleanFallout { unit } => self.can_clean_fallout(unit),
        }
    }

    pub(crate) fn unit_options(&self, id: UnitId) -> Vec<Family> {
        self.unit_commands(id).families().collect()
    }

    pub(crate) fn families(&self) -> impl Iterator<Item = Family> {
        let mut all = UnitOptions::default();
        for scope in self.scopes() {
            match scope {
                DecisionScope::Unit(id) => {
                    let unit = self.unit_commands(id);
                    all.known.extend(unit.known);
                    all.recalls.extend(unit.recalls);
                    all.strikes.extend(unit.strikes);
                    all.launches.extend(unit.launches);
                    all.bombing.extend(unit.bombing);
                    all.airlift.extend(unit.airlift);
                }
                DecisionScope::MissileSilo(plot) => {
                    self.launch_commands(Launcher::MissileSilo(plot), &mut all.launches);
                }
            }
        }
        all.families()
    }

    fn unit_commands(&self, id: UnitId) -> UnitOptions {
        let mut options = UnitOptions::default();
        let Some(unit) = self.facts.owned_unit(id).filter(|unit| unit.hp > 0) else {
            return options;
        };
        match self.recall_offer(id) {
            Some(Offer::Known) => options.known.push(Command::ReturnToBase { unit: id }),
            Some(Offer::Recall) => options.recalls.push(Command::ReturnToBase { unit: id }),
            _ => {}
        }
        if !unit.movement.is_empty()
            && (self.facts.aircraft(id).is_some() || self.stock_aircraft(unit))
        {
            self.rebase_options(id, &mut options.known);
            if let Some((home, range)) = self.ready_patrol(id) {
                options
                    .known
                    .extend(self.facts.visible_within(home, range).filter_map(|plot| {
                        self.patrol_destination(plot)
                            .then_some(Command::Patrol { unit: id, plot })
                    }));
            }
            self.launch_commands(Launcher::Bomber(id), &mut options.launches);
        }
        if let Ok(strikes) = combat::StrikeQuery::new(self.rules, self.facts, id) {
            options.strikes.extend(strikes.commands(id));
        }
        if unit.kind == "nuclear_submarine" {
            self.launch_commands(Launcher::NuclearSubmarine(id), &mut options.launches);
        }
        if self.can_clean_fallout(id) {
            options.known.push(Command::CleanFallout { unit: id });
        }
        options.bombing = pillage::for_unit(self.rules, self.facts, id);
        options.airlift = airlift::for_unit(self.rules, self.facts, id);
        options
    }

    fn stock_aircraft(&self, unit: &Unit) -> bool {
        rebase::stock(self.rules)
            && self
                .rules
                .units
                .get_kind(&unit.kind)
                .is_some_and(|definition| definition.domain == Domain::Air)
    }

    pub(crate) fn launch_options(&self, launcher: Launcher) -> Vec<Family> {
        let mut commands = Vec::new();
        self.launch_commands(launcher, &mut commands);
        Offer::Combat.family(commands).into_iter().collect()
    }

    fn known_base_plot(&self, base: Base) -> Option<PlotId> {
        match base {
            Base::City(id) => self
                .game
                .cities
                .get(id)
                .filter(|city| city.owner == self.actor)
                .map(|city| city.plot),
            Base::Aerodrome(id) => {
                let district = self.game.districts.get(id).filter(|district| {
                    district.kind == DistrictKind::Aerodrome
                        && crate::production::district_operational(district)
                })?;
                self.game
                    .cities
                    .get(district.city)
                    .filter(|city| city.owner == self.actor && city.districts.contains(&id))?;
                Some(district.plot)
            }
            Base::Airstrip(plot) => self
                .player
                .known_plots
                .get(&plot)
                .filter(|tile| known_airstrip_site(tile, self.actor))
                .map(|_| plot),
            Base::Carrier(id) => self
                .facts
                .owned_unit(id)
                .filter(|unit| {
                    self.rules
                        .units
                        .get_kind(&unit.kind)
                        .is_some_and(|def| def.class == UnitClass::NavalCarrier)
                })
                .map(|unit| unit.plot),
        }
    }

    fn rebase_options(&self, id: UnitId, commands: &mut Vec<Command>) {
        if rebase::stock(self.rules) {
            if let Some(rebase) = rebase::StockRebase::new(self.rules, self.game, self.actor, id) {
                commands.extend(
                    rebase
                        .options(|base| self.occupied_base_count(base))
                        .map(|base| Command::Rebase { unit: id, base }),
                );
            }
            return;
        }
        let Ok((unit, current_base, _)) =
            ready_with_access(self.rules, self.game, self.actor, id, |base| {
                let (owner, plot, _) = base_info(self.rules, self.game, base)?;
                self.base_access.allows(base, owner, plot).then_some(plot)
            })
        else {
            return;
        };
        let range = required_unit_definition(self.rules, &unit.kind)
            .movement
            .max(0) as u32
            * 2;
        let mut bases = Vec::new();
        for &id in &self.player.cities {
            let Some(city) = self
                .game
                .cities
                .get(id)
                .filter(|city| city.owner == self.actor)
            else {
                continue;
            };
            bases.push(Base::City(id));
            bases.extend(city.districts.iter().copied().map(Base::Aerodrome));
        }
        let (start, end) = self.facts.range_rows(unit.plot, range);
        bases.extend(
            self.player
                .known_plots
                .range(start..=end)
                .filter_map(|(&plot, tile)| {
                    known_airstrip_site(tile, self.actor).then_some(Base::Airstrip(plot))
                }),
        );
        bases.extend(self.player.units.iter().copied().map(Base::Carrier));
        bases.sort_unstable();
        commands.extend(bases.into_iter().filter_map(|base| {
            let known = self.known_base_plot(base)?;
            if base == current_base || !self.in_range(unit.plot, known, range) {
                return None;
            }
            let (owner, plot, capacity) = base_info(self.rules, self.game, base)?;
            (self.occupied_base_count(base) < capacity
                && self.base_access.allows(base, owner, plot)
                && self.in_range(unit.plot, plot, range))
            .then_some(Command::Rebase { unit: id, base })
        }));
    }

    fn occupied_base_count(&self, base: Base) -> usize {
        self.occupied_bases
            .get_or_init(|| {
                let mut occupied = BTreeMap::new();
                for (&id, aircraft) in &self.game.systems.air.aircraft {
                    if matches_installed_base(self.game, id, aircraft.base) {
                        *occupied.entry(aircraft.base).or_default() += 1;
                    }
                }
                occupied
            })
            .get(&base)
            .copied()
            .unwrap_or(0)
    }

    fn recall_offer(&self, id: UnitId) -> Option<Offer> {
        let base = recall_base(self.rules, self.game, self.actor, id).ok()?;
        let (owner, plot) = if let Base::Airstrip(plot) = base {
            // The patrol remembers its parent plot. Sight is needed to tell
            // whether the Airstrip there remains usable.
            let Some(tile) = self.facts.strike_tile(plot) else {
                return Some(Offer::Recall);
            };
            if !intact_airstrip(tile) {
                return None;
            }
            (tile.owner, plot)
        } else {
            let (owner, plot, _) = base_info(self.rules, self.game, base)?;
            (owner, plot)
        };
        if !owner_access(self.actor, owner) {
            return None;
        }
        if !fixed_airfield(base) {
            return Some(Offer::Known);
        }
        let blocked = self.player.visible.contains(&plot)
            && self.facts.any_unit_at(self.rules, plot, |_, unit| {
                unit.hp > 0
                    && self.facts.at_war(unit.owner)
                    && blocks_airfield_access(self.rules, owner, unit.kind, unit.embarked)
            });
        (!blocked).then_some(Offer::Recall)
    }

    fn ready_patrol(&self, id: UnitId) -> Option<(PlotId, u32)> {
        let unit = self.facts.owned_unit(id)?;
        let definition = self.rules.units.get_kind(&unit.kind)?;
        if unit.hp <= 0
            || unit.movement.is_empty()
            || definition.domain != Domain::Air
            || definition.class != UnitClass::AirFighter
        {
            return None;
        }
        let base = self.facts.aircraft(id)?.base;
        let home = patrol_origin(self.rules, self.game, id, base, || {
            let home = self.known_base_plot(base)?;
            let neutral = matches!(base, Base::Airstrip(plot) if self.player.known_plots[&plot].owner.is_none());
            (!fixed_airfield(base)
                || !self.facts.any_unit_at(self.rules, home, |_, unit| {
                    unit.hp > 0
                        && (neutral || !unit.embarked)
                        && blocking_surface_kind(self.rules, unit.kind)
                        && self.facts.at_war(unit.owner)
                }))
            .then_some(home)
        })?;
        Some((home, definition.movement.max(0) as u32))
    }

    fn patrol_destination(&self, plot: PlotId) -> bool {
        self.facts.visible_tile(plot).is_some_and(|tile| {
            tile.owner.is_none_or(|owner| {
                owner == self.actor
                    || crate::diplomacy::alliance(self.game, self.actor, owner).is_some()
            })
        })
    }

    fn arsenal(&self) -> Option<&Arsenal> {
        self.game
            .systems
            .air
            .arsenals
            .get(&self.actor)
            .filter(|arsenal| arsenal.nuclear > 0 || arsenal.thermonuclear > 0)
    }

    fn device_available(&self, device: Device) -> bool {
        self.arsenal().is_some_and(|arsenal| match device {
            Device::Nuclear => arsenal.nuclear > 0,
            Device::Thermonuclear => arsenal.thermonuclear > 0,
        })
    }

    fn silo_known(&self, tile: &Plot) -> bool {
        tile.owner == Some(self.actor)
            && tile.improvement.as_ref().is_some_and(|improvement| {
                improvement.kind == "missile_silo" && !improvement.pillaged
            })
    }

    fn launch_origin(&self, launcher: Launcher) -> Option<(PlotId, u32)> {
        self.arsenal()?;
        match launcher {
            Launcher::MissileSilo(plot) => self
                .player
                .known_plots
                .get(&plot)
                .filter(|tile| self.silo_known(tile))
                .map(|_| (plot, 12)),
            Launcher::Bomber(id) => {
                let unit = if rebase::stock(self.rules) {
                    ready_for_air_attack(self.rules, self.game, self.actor, id).ok()?
                } else {
                    self.facts.aircraft(id)?;
                    self.facts
                        .owned_unit(id)
                        .filter(|unit| !unit.movement.is_empty())?
                };
                wmd::bomber_origin(self.rules, unit)
            }
            Launcher::NuclearSubmarine(id) => {
                let unit = self.facts.owned_unit(id).filter(|unit| {
                    unit.kind == "nuclear_submarine"
                        && wmd::unit_can_deploy_wmd(self.rules, unit)
                        && !unit.movement.is_empty()
                        && unit.attacks_remaining > 0
                })?;
                Some((unit.plot, 12))
            }
        }
    }

    fn launch_commands(&self, launcher: Launcher, commands: &mut Vec<Command>) {
        let Some((from, range)) = self.launch_origin(launcher) else {
            return;
        };
        let (start, end) = self.facts.range_rows(from, range);
        let revealed: BTreeSet<_> = self
            .player
            .discovered
            .range(start..=end)
            .chain(self.player.visible.range(start..=end))
            .copied()
            .collect();
        for device in [Device::Nuclear, Device::Thermonuclear] {
            if self.device_available(device) {
                commands.extend(revealed.iter().copied().filter_map(|plot| {
                    wmd::in_launch_range(self.facts.distance(from, plot), device, range).then_some(
                        Command::Launch {
                            launcher,
                            device,
                            plot,
                        },
                    )
                }));
            }
        }
    }

    fn can_clean_fallout(&self, id: UnitId) -> bool {
        contamination::allows(self.rules, self.facts, id)
    }

    fn in_range(&self, from: PlotId, to: PlotId, range: u32) -> bool {
        self.facts
            .distance(from, to)
            .is_some_and(|distance| distance <= range)
    }
}
