use super::*;

pub(super) fn stock(rules: &Ruleset) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
}

/// Range uses the aircraft's current modified maximum, not its remaining
/// movement or the allowance recorded at the start of the activation.
pub(super) fn stock_range(rules: &Ruleset, game: &Game, id: UnitId) -> Option<u32> {
    let quarters = crate::query::unescorted_unit_stats(rules, game, id)?
        .movement
        .quarters();
    Some((quarters / 2) as u32)
}

pub(super) struct StockRebase<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    unit: &'a Unit,
    current: Option<&'a Aircraft>,
    range: u32,
}

impl<'a> StockRebase<'a> {
    pub(super) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        id: UnitId,
    ) -> Option<Self> {
        let player = game.players.get(actor).filter(|player| player.alive)?;
        let unit = game
            .units
            .get(id)
            .filter(|u| u.owner == actor && u.hp > 0 && !u.movement.is_empty())?;
        if rules.units.get(unit.kind.as_str())?.domain != Domain::Air {
            return None;
        }
        Some(Self {
            rules,
            game,
            actor,
            player,
            unit,
            current: game.systems.air.aircraft.get(&id),
            range: stock_range(rules, game, id)?,
        })
    }

    fn disclosed_plot(&self, base: Base) -> Option<PlotId> {
        match base {
            Base::Airstrip(plot) => (self.player.visible.contains(&plot)
                || self.player.known_plots.get(&plot).is_some_and(|tile| {
                    is_airstrip(tile)
                        && airstrip_owner(self.rules, self.game, plot, tile) == Some(self.actor)
                }))
            .then_some(plot),
            _ => {
                let (owner, plot, _) = base_info(self.rules, self.game, base)?;
                (owner == Some(self.actor)).then_some(plot)
            }
        }
    }

    pub(super) fn prepare(&self, base: Base) -> Result<(Base, PlotId), &'static str> {
        let plot = self.disclosed_plot(base).ok_or(match base {
            Base::Airstrip(_) => "airstrip is not known as an available base",
            _ => "invalid air base",
        })?;
        if self.in_range(plot)
            && self.resolve(plot, &|base| occupancy(self.game, base)) == Some(base)
        {
            Ok((base, plot))
        } else {
            Err("rebase capacity, access or range failed")
        }
    }

    fn in_range(&self, plot: PlotId) -> bool {
        (plot != self.unit.plot || self.current.is_some_and(|a| a.patrol.is_some()))
            && self
                .game
                .board
                .distance(self.unit.plot, plot)
                .is_some_and(|distance| distance <= self.range)
    }

    fn resolve(&self, plot: PlotId, occupied: &impl Fn(Base) -> usize) -> Option<Base> {
        let tile = self.game.board.get(plot)?;
        let has_room = |base| {
            base_info(self.rules, self.game, base).is_some_and(|(owner, base_plot, capacity)| {
                owner == Some(self.actor)
                    && base_plot == plot
                    && (occupied(base) < capacity || self.current.is_some_and(|a| a.base == base))
            })
        };
        let district = tile
            .city
            .map(Base::City)
            .or_else(|| tile.district.map(Base::Aerodrome));
        if let Some(base) = district
            && has_room(base)
            && !self.district_occupied(plot)
        {
            return Some(base);
        }
        if let Some(base) = self
            .game
            .units
            .ids_at_plot_in_entry_order(plot)
            .into_iter()
            .filter(|&id| self.game.units.get(id).is_some_and(|unit| unit.hp > 0))
            .map(Base::Carrier)
            .find(|&base| has_room(base))
        {
            return Some(base);
        }
        let base = Base::Airstrip(plot);
        has_room(base).then_some(base)
    }

    fn district_occupied(&self, plot: PlotId) -> bool {
        self.game.units.iter().any(|(id, unit)| {
            unit.plot == plot
                && hostile_occupant(self.game, self.actor, unit)
                && !deployed(self.game, id)
                && self
                    .rules
                    .units
                    .get(unit.kind.as_str())
                    .is_some_and(|def| def.melee > 0 || def.ranged > 0 || def.bombard > 0)
        })
    }

    pub(super) fn options(&self) -> impl Iterator<Item = Base> + '_ {
        let cities = self.player.cities.iter().copied().flat_map(|id| {
            self.game
                .cities
                .get(id)
                .filter(|c| c.owner == self.actor)
                .into_iter()
                .flat_map(move |city| {
                    std::iter::once(Base::City(id))
                        .chain(city.districts.iter().copied().map(Base::Aerodrome))
                })
        });
        let carriers = self.player.units.iter().copied().map(Base::Carrier);
        let width = self.game.board.width.max(1);
        let row = self.unit.plot.0 / width;
        let start = row.saturating_sub(self.range).saturating_mul(width);
        let end = row
            .saturating_add(self.range)
            .saturating_mul(width)
            .saturating_add(width - 1);
        let strips = self
            .player
            .visible
            .range(PlotId(start)..=PlotId(end))
            .copied()
            .map(Base::Airstrip);

        let mut occupied = BTreeMap::new();
        for aircraft in self.game.systems.air.aircraft.values() {
            *occupied.entry(aircraft.base).or_insert(0) += 1;
        }
        cities.chain(carriers).chain(strips).filter(move |&base| {
            base_info(self.rules, self.game, base).is_some_and(|(owner, plot, _)| {
                owner == Some(self.actor)
                    && self.in_range(plot)
                    && self.resolve(plot, &|base| occupied.get(&base).copied().unwrap_or(0))
                        == Some(base)
            })
        })
    }
}
