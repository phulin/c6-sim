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

        let cycles = CitizenFocus::YIELD_PRESETS
            .into_iter()
            .filter(move |_| true)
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
            Command::BuyTile { plot, .. } => {
                // Current purchase permission is disclosed only for charted lots.
                self.player.known_plots.contains_key(&plot)
                    && !self.owned.territory.contains(&plot)
                    && tile_purchase_quote(self.rules, self.game, self.city, self.owned, plot)
                        .and_then(TilePurchaseQuote::affordable_cost)
                        .is_some()
            }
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
        let city = self.city;
        let mut push =
            |command| commands.push(EngineCommand::System(SystemCommand::CityEconomy(command)));
        let can_buy = TilePurchaseFacts::allows_kind(self.player.kind);
        let can_swap = self.player.cities.len() >= 2;
        if can_buy || can_swap {
            let lots = self.claim_frontier();
            if can_buy {
                let owner = std::cell::LazyCell::new(|| {
                    TilePurchaseFacts::read(self.rules, self.game, self.city, self.owned.owner)
                });
                for &plot in &lots {
                    let Some((distance, tile)) =
                        border_lot_in_range(self.game, self.owned, plot, TILE_PURCHASE_RADIUS)
                    else {
                        continue;
                    };
                    if self.player.known_plots.contains_key(&plot)
                        && owner.is_some_and(|facts| {
                            facts
                                .quote(distance, tile.terrain)
                                .affordable_cost()
                                .is_some()
                        })
                    {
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

    fn claim_frontier(&self) -> Vec<PlotId> {
        let mut frontier = Vec::new();
        let mut neighbors = [PlotId(0); 6];
        for &plot in &self.owned.territory {
            if is_current_claim(self.game, self.owned, plot) {
                frontier.extend_from_slice(self.game.board.neighbors_into(plot, &mut neighbors));
            }
        }
        frontier.sort_unstable();
        frontier.dedup();
        frontier.retain(|plot| !self.owned.territory.contains(plot));
        frontier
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
        {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::Board,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn claim_frontier_matches_individual_options_in_plot_order() {
        let rules = Ruleset::stock();
        let original = new_game(&rules, GameConfig::default()).unwrap();
        let actor = original.active_player;
        for (width, wrap) in [(13, false), (13, true), (2, true), (1, true)] {
            let mut game = original.clone();
            game.board = Board::new(width, 13, wrap, Plot::default());
            let plot_at_row = |row: u32| PlotId(row * width);
            let center = plot_at_row(6);
            let donor_center = plot_at_row(12);
            let swap = plot_at_row(7);
            let fringe = plot_at_row(2);
            let city = game.cities.insert(City {
                owner: actor,
                plot: center,
                territory: [center, fringe].into(),
                ..City::default()
            });
            let donor = game.cities.insert(City {
                owner: actor,
                plot: donor_center,
                territory: [donor_center, swap].into(),
                ..City::default()
            });
            for plot in [center, donor_center, swap, fringe] {
                game.board.get_mut(plot).unwrap().owner = Some(actor);
            }
            game.board.get_mut(center).unwrap().city = Some(city);
            game.board.get_mut(donor_center).unwrap().city = Some(donor);
            let player = game.players.get_mut(actor).unwrap();
            player.cities = vec![city, donor];
            player.gold.set_cents(i32::MAX);
            player.known_plots = game
                .board
                .ids()
                .filter(|&plot| plot != plot_at_row(5))
                .map(|plot| (plot, game.board.get(plot).unwrap().clone()))
                .collect::<BTreeMap<_, _>>()
                .into();

            let choices = Choices::new(&rules, &game, actor, city).unwrap();
            let buys = game.board.ids().map(|plot| Command::BuyTile { city, plot });
            let swaps = game.board.ids().map(|plot| Command::SwapTile {
                city,
                from_city: donor,
                plot,
            });
            let expected: Vec<_> = buys
                .chain(swaps)
                .filter(|command| choices.allows(command))
                .map(|command| EngineCommand::System(SystemCommand::CityEconomy(command)))
                .collect();
            let actual: Vec<_> = choices
                .options()
                .into_iter()
                .filter(|command| {
                    matches!(
                        command,
                        EngineCommand::System(SystemCommand::CityEconomy(
                            Command::BuyTile { .. } | Command::SwapTile { .. }
                        ))
                    )
                })
                .collect();

            assert_eq!(actual, expected, "width {width}, wrap {wrap}");
            assert!(choices.allows(&Command::BuyTile {
                city,
                plot: plot_at_row(3),
            }));
            assert!(choices.allows(&Command::SwapTile {
                city,
                from_city: donor,
                plot: swap,
            }));
        }
    }
}
