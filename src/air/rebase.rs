use super::*;

pub(super) fn stock(rules: &Ruleset) -> bool {
    rules.id == crate::content::STOCK_RULESET_ID
}

/// Range uses the aircraft's current modified maximum, not its remaining
/// movement or the allowance recorded at the start of the activation.
fn stock_range(rules: &Ruleset, game: &Game, id: UnitId) -> Option<u32> {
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
    origin: PlotId,
    excluded: Option<&'a BTreeMap<Base, PlotId>>,
    range: u32,
}

impl<'a> StockRebase<'a> {
    pub(super) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        id: UnitId,
    ) -> Option<Self> {
        let query = Self::for_aircraft(rules, game, actor, id)?;
        (!query.unit.movement.is_empty()).then_some(query)
    }

    pub(super) fn forced(
        rules: &'a Ruleset,
        game: &'a Game,
        id: UnitId,
        origin: PlotId,
        excluded: &'a BTreeMap<Base, PlotId>,
    ) -> Option<(Base, PlotId)> {
        let actor = game.units.get(id)?.owner;
        let mut query = Self::for_aircraft(rules, game, actor, id)?;
        query.origin = origin;
        query.excluded = Some(excluded);
        let base = query.options(|base| occupancy(game, base)).next()?;
        Some((base, base_info(rules, game, base)?.1))
    }

    fn for_aircraft(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        id: UnitId,
    ) -> Option<Self> {
        let player = game.players.get(actor).filter(|player| player.alive)?;
        let unit = game
            .units
            .get(id)
            .filter(|u| u.owner == actor && u.hp > 0)?;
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
            origin: unit.plot,
            excluded: None,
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
        (plot != self.unit.plot || self.intercepting())
            && self
                .game
                .board
                .distance(self.origin, plot)
                .is_some_and(|distance| distance <= self.range)
    }

    fn intercepting(&self) -> bool {
        self.current.is_some_and(|a| a.patrol.is_some())
    }

    fn can_pair(
        &self,
        base: Base,
        info: (Option<PlayerId>, PlotId, usize),
        plot: PlotId,
        occupied: &impl Fn(Base) -> usize,
    ) -> bool {
        let (owner, base_plot, capacity) = info;
        owner == Some(self.actor)
            && base_plot == plot
            && !self.excluded.is_some_and(|bases| bases.contains_key(&base))
            && (!matches!(base, Base::Airstrip(_)) || !self.airstrip_occupation())
            && if self.current.is_some_and(|a| a.base == base) {
                self.intercepting()
            } else {
                occupied(base) < capacity
            }
    }

    fn airstrip_occupation(&self) -> bool {
        // The stock Rebase check uses the Airstrip type ordinal where the
        // improvement occupation query expects a plot index.
        const AIRSTRIP_TYPE_AS_PLOT: PlotId = PlotId(13);
        self.game
            .board
            .get(AIRSTRIP_TYPE_AS_PLOT)
            .is_some_and(|tile| {
                tile.improvement.is_some()
                    && if is_airstrip(tile) {
                        airstrip_owner(self.rules, self.game, AIRSTRIP_TYPE_AS_PLOT, tile)
                            == Some(self.actor)
                    } else {
                        tile.owner == Some(self.actor)
                    }
            })
            && stock_occupied(self.rules, self.game, self.actor, AIRSTRIP_TYPE_AS_PLOT)
    }

    fn resolve(&self, plot: PlotId, occupied: &impl Fn(Base) -> usize) -> Option<Base> {
        let tile = self.game.board.get(plot)?;
        let has_room = |base| {
            base_details(
                self.rules,
                self.game,
                base,
                matches!(base, Base::Airstrip(_)),
            )
            .is_some_and(|info| self.can_pair(base, info, plot, occupied))
        };
        let district = tile
            .city
            .map(Base::City)
            .or_else(|| tile.district.map(Base::Aerodrome));
        if let Some(base) = district
            && has_room(base)
            && !stock_occupied(self.rules, self.game, self.actor, plot)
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

    pub(super) fn options<'q>(
        &'q self,
        occupied: impl Fn(Base) -> usize + 'q,
    ) -> impl Iterator<Item = Base> + 'q {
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
        let row = self.origin.0 / width;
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

        let occupied_origin = stock_occupied(self.rules, self.game, self.actor, self.origin);
        let mut offered = BTreeSet::new();
        cities
            .chain(carriers)
            .chain(strips)
            .filter_map(move |base| {
                let info = base_info(self.rules, self.game, base)?;
                let plot = info.1;
                if !self.in_range(plot)
                    || occupied_origin && matches!(base, Base::City(_) | Base::Aerodrome(_))
                    || !self.can_pair(base, info, plot, &occupied)
                {
                    return None;
                }
                let resolved = self.resolve(plot, &occupied)?;
                offered.insert(resolved).then_some(resolved)
            })
    }
}

pub(super) fn stock_occupied(rules: &Ruleset, game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    game.units.iter().any(|(id, unit)| {
        unit.plot == plot
            && hostile_occupant(game, actor, unit)
            && !deployed(game, id)
            && rules
                .units
                .get(unit.kind.as_str())
                .is_some_and(|def| def.melee > 0 || def.ranged > 0 || def.bombard > 0)
    })
}
