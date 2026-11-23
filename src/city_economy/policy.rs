use super::*;
use crate::{engine::Command as EngineCommand, systems::SystemCommand};

pub(crate) struct Choices<'g> {
    rules: &'g Ruleset,
    game: &'g Game,
    player: &'g Player,
    city: CityId,
    owned: &'g City,
    state: Option<&'g CityState>,
}

impl<'g> Choices<'g> {
    pub(crate) fn new(
        rules: &'g Ruleset,
        game: &'g Game,
        actor: PlayerId,
        city: CityId,
    ) -> Option<Self> {
        Some(Self {
            rules,
            game,
            player: game.players.get(actor)?,
            city,
            owned: owned_city(game, actor, city).ok()?,
            state: city_state(game, city),
        })
    }

    pub(crate) fn allows_focus(&self, focus: CitizenFocus) -> bool {
        validate_focus_change(self.rules, self.owned, focus).is_ok()
    }

    pub(crate) fn allows_assignment(&self, plot: PlotId, worked: bool) -> bool {
        // A city's territory is in its owner's sight. Bound the legacy
        // assignment permission to tiles currently owned by the actor.
        self.owned.territory.contains(&plot)
            && self
                .game
                .board
                .get(plot)
                .is_some_and(|tile| tile.owner == Some(self.owned.owner))
            && validate_tile_lock(self.rules, self.game, self.owned, self.state, plot, worked)
                .is_ok()
    }

    pub(crate) fn primitive_options(&self) -> impl Iterator<Item = EngineCommand> + '_ {
        let current = self.owned.focus;
        let stock = uses_stored_workforce(self.rules);
        let cycles = CitizenFocus::YIELD_PRESETS
            .into_iter()
            .filter(move |_| stock)
            .map(move |(channel, _)| current.cycle(channel))
            .filter(|focus| matches!(focus, CitizenFocus::Preferences(_)));
        std::iter::once(CitizenFocus::Balanced)
            .chain(CitizenFocus::YIELD_PRESETS.map(|(_, focus)| focus))
            .filter(|&focus| self.allows_focus(focus))
            .chain(cycles)
            .map(|focus| EngineCommand::SetCitizenFocus {
                city: self.city,
                focus,
            })
            .chain(self.owned.territory.iter().filter_map(|&plot| {
                let worked = !is_locked(self.state, plot);
                self.allows_assignment(plot, worked)
                    .then_some(EngineCommand::AssignCitizen {
                        city: self.city,
                        plot,
                        worked,
                    })
            }))
    }

    pub(crate) fn allows(&self, command: &Command) -> bool {
        debug_assert_eq!(command.city(), self.city);
        match *command {
            Command::BuyTile { plot, .. } => self
                .purchase_cost(plot, || {
                    TilePurchaseOwnerFacts::read(self.rules, self.game, self.owned.owner)
                })
                .is_some(),
            Command::SwapTile {
                from_city, plot, ..
            } => self.swap_donor(plot) == Some(from_city),
            Command::LockTile { plot, locked, .. } => {
                self.workable_tile(plot)
                    && validate_lock_change(self.owned, self.state, plot, locked).is_ok()
            }
            Command::AssignSpecialists {
                district, count, ..
            } => self.district(district).is_some_and(|d| {
                let slots = specialist_slots_for_district(self.rules, d);
                slots != 0
                    && specialist_assignment(self.state, district) != Some(count)
                    && specialist_limit(self.owned, self.state, district, slots)
                        .is_some_and(|limit| count <= limit)
            }),
            Command::ClearSpecialistAssignment { district, .. } => {
                self.district(district).is_some()
                    && specialist_assignment(self.state, district).is_some()
            }
        }
    }

    pub(crate) fn options(&self) -> Vec<EngineCommand> {
        let mut commands: Vec<_> = self.primitive_options().collect();
        self.append_system_options(&mut commands);
        commands
    }

    pub(crate) fn append_system_options(&self, commands: &mut Vec<EngineCommand>) {
        let geometry = self.game.board.geometry();
        let city = self.city;
        let mut push =
            |command| commands.push(EngineCommand::System(SystemCommand::CityEconomy(command)));
        let can_buy = TilePurchaseOwnerFacts::allows_kind(self.player.kind);
        let can_swap = self.player.cities.len() >= 2;
        if can_buy || can_swap {
            let lots = local_plots(
                geometry,
                self.owned.plot,
                TILE_PURCHASE_RADIUS.max(TILE_SWAP_RADIUS),
            );
            if can_buy {
                let owner = std::cell::LazyCell::new(|| {
                    TilePurchaseOwnerFacts::read(self.rules, self.game, self.owned.owner)
                });
                for &plot in &lots {
                    if self.purchase_cost(plot, || *owner).is_some() {
                        push(Command::BuyTile { city, plot });
                    }
                }
            }
            if can_swap {
                for plot in lots {
                    if let Some(from_city) = self.swap_donor(plot) {
                        push(Command::SwapTile {
                            from_city,
                            city,
                            plot,
                        });
                    }
                }
            }
        }
        for &plot in &self.owned.territory {
            if self.workable_tile(plot)
                && let Some(command) = lock_choice(city, self.owned, self.state, plot)
            {
                push(command);
            }
        }
        for &district in &self.owned.districts {
            if let Some(d) = self.district(district) {
                specialist_choices(self.rules, city, self.owned, self.state, district, d)
                    .for_each(&mut push);
            }
        }
    }

    fn purchase_cost(
        &self,
        plot: PlotId,
        owner: impl FnOnce() -> Option<TilePurchaseOwnerFacts>,
    ) -> Option<i32> {
        // Current purchase permission is disclosed only for charted local lots.
        if !is_known_purchase_lot(
            self.game.board.geometry(),
            self.owned,
            plot,
            &self.player.known_plots,
        ) {
            return None;
        }
        quote_border_lot(self.game, self.owned, plot, owner)?.affordable_cost()
    }

    fn swap_donor(&self, plot: PlotId) -> Option<CityId> {
        validate_tile_swap(
            self.rules,
            self.game,
            self.city,
            self.owned,
            plot,
            None,
            Some(self.player),
        )
        .ok()
    }

    pub(crate) fn swap_has_unseen_neighbors(&self, plot: PlotId) -> bool {
        uses_stock_tile_swaps(self.rules) && {
            let mut neighbors = [PlotId(0); 6];
            self.game
                .board
                .neighbors_into(plot, &mut neighbors)
                .iter()
                .any(|neighbor| !self.player.visible.contains(neighbor))
        }
    }

    fn workable_tile(&self, plot: PlotId) -> bool {
        let actor = self.owned.owner;
        plot != self.owned.plot
            && self.owned.territory.contains(&plot)
            && self
                .game
                .board
                .distance(self.owned.plot, plot)
                .is_some_and(|d| d <= 3)
            && self.player.known_plots.get(&plot).is_some_and(|tile| {
                crate::query::workable_plot_with_mountain_check(self.rules, actor, tile, || {
                    crate::civilization::traits::can_work_mountains(self.rules, self.player)
                })
            })
            && !self.game.world.wonder_sites.get(&plot).is_some_and(|site| {
                self.player.visible.contains(&plot)
                    || self
                        .game
                        .cities
                        .get(site.city)
                        .is_some_and(|c| c.owner == actor)
            })
    }

    fn district(&self, district: DistrictId) -> Option<&District> {
        if !self.owned.districts.contains(&district) {
            return None;
        }
        self.game
            .districts
            .get(district)
            .filter(|d| d.city == self.city)
    }
}

pub(crate) fn lock_choice(
    city: CityId,
    owned: &City,
    state: Option<&CityState>,
    plot: PlotId,
) -> Option<Command> {
    let locked = !is_locked(state, plot);
    validate_lock_change(owned, state, plot, locked).ok()?;
    Some(Command::LockTile { city, plot, locked })
}

pub(crate) fn specialist_choices(
    rules: &Ruleset,
    city: CityId,
    owned: &City,
    state: Option<&CityState>,
    district: DistrictId,
    d: &District,
) -> impl Iterator<Item = Command> {
    let old = specialist_assignment(state, district);
    let slots = specialist_slots_for_district(rules, d);
    let limit = (slots != 0)
        .then(|| specialist_limit(owned, state, district, slots))
        .flatten();
    old.map(|_| Command::ClearSpecialistAssignment { city, district })
        .into_iter()
        .chain(
            limit
                .into_iter()
                .flat_map(|limit| 0..=limit)
                .filter(move |&count| Some(count) != old)
                .map(move |count| Command::AssignSpecialists {
                    city,
                    district,
                    count,
                }),
        )
}
