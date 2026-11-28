use super::*;
use crate::hex::Hex;
use crate::model::DistrictKind;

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
    position: Option<PlotId>,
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
        let unit = game
            .units
            .get(id)
            .filter(|unit| !unit.movement.is_empty())?;
        Self::for_aircraft(rules, game, actor, id, unit.plot)
    }

    pub(super) fn forced(
        rules: &'a Ruleset,
        game: &'a Game,
        id: UnitId,
        origin: PlotId,
        excluded: &'a BTreeMap<Base, PlotId>,
    ) -> Option<(Base, PlotId)> {
        let actor = game.units.registered_owner(id)?;
        let mut query = Self::for_aircraft(rules, game, actor, id, origin)?;
        query.excluded = Some(excluded);
        query.first_forced_destination()
    }

    pub(super) fn forced_from_position(
        rules: &'a Ruleset,
        game: &'a Game,
        id: UnitId,
    ) -> Option<(Base, PlotId)> {
        let unit = game.units.get(id)?;
        Self::for_aircraft(rules, game, unit.owner, id, unit.plot)?.first_forced_destination()
    }

    fn first_forced_destination(&self) -> Option<(Base, PlotId)> {
        let occupied = |base| occupancy(self.game, base);
        let district_blocked = stock_occupied(self.rules, self.game, self.actor, self.origin);
        let districts = (!district_blocked)
            .then(|| self.district_candidates())
            .into_iter()
            .flatten();
        let carriers = self
            .game
            .units
            .ids_for_owner_in_slot_order(self.actor)
            .filter(|&id| self.game.units.get(id).is_some_and(|unit| unit.hp > 0))
            .map(Base::Carrier);
        let strips = self
            .improvement_search_plots()
            .filter(|plot| self.player.visible.contains(plot))
            .map(Base::Airstrip);
        let plot = districts.chain(carriers).chain(strips).find_map(|base| {
            let info = base_info(self.rules, self.game, base)?;
            (self.in_range(info.1) && self.can_pair(base, info, info.1, &occupied))
                .then_some(info.1)
        })?;
        // The candidate list ranks plots. Binding starts afresh at the first
        // plot and can fail, including if a district there is occupied.
        Some((self.resolve(plot, &occupied)?, plot))
    }

    fn district_candidates(&self) -> impl Iterator<Item = Base> + '_ {
        let legacy_city_centers = self.player.cities.iter().copied().filter_map(|id| {
            let city = self.game.cities.get(id)?;
            (!city.districts.iter().any(|&district| {
                self.game
                    .districts
                    .get(district)
                    .is_some_and(|d| d.kind == DistrictKind::CityCenter)
            }))
            .then_some(Base::City(id))
        });
        legacy_city_centers.chain(
            self.game
                .stock_districts_in_order(self.actor)
                .into_iter()
                .filter_map(|site| {
                    let DistrictSlotSite::District(id) = site else {
                        return None;
                    };
                    let district = self.game.districts.get(id)?;
                    if !crate::production::district_operational(district) {
                        return None;
                    }
                    match district.kind {
                        DistrictKind::CityCenter => Some(Base::City(district.city)),
                        DistrictKind::Aerodrome => Some(Base::Aerodrome(id)),
                        _ => None,
                    }
                }),
        )
    }

    fn improvement_search_plots(&self) -> impl Iterator<Item = PlotId> + '_ {
        // Visit each corner, then the plots along its side, before opening the next ring.
        const SIDES: [((i32, i32), (i32, i32)); 6] = [
            ((0, 1), (-1, 0)),
            ((-1, 0), (1, -1)),
            ((1, -1), (0, 1)),
            ((0, -1), (1, 0)),
            ((1, 0), (-1, 1)),
            ((-1, 1), (0, -1)),
        ];
        let geometry = self.game.board.geometry();
        let radius = self.range.min(
            self.game
                .board
                .height
                .saturating_add(self.game.board.width)
                .min(i32::MAX as u32),
        ) as i32;
        std::iter::once(self.origin).chain(geometry.hex(self.origin).into_iter().flat_map(
            move |center| {
                (1..=radius).flat_map(move |radius| {
                    SIDES
                        .into_iter()
                        .flat_map(move |((corner_q, corner_r), (step_q, step_r))| {
                            (0..radius).filter_map(move |offset| {
                                geometry.id_at(Hex {
                                    q: center.q + corner_q * radius + step_q * offset,
                                    r: center.r + corner_r * radius + step_r * offset,
                                })
                            })
                        })
                })
            },
        ))
    }

    fn for_aircraft(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        id: UnitId,
        origin: PlotId,
    ) -> Option<Self> {
        let player = game.players.get(actor).filter(|player| player.alive)?;
        let is_aircraft = |kind: &UnitKind| {
            rules
                .units
                .get_kind(kind)
                .is_some_and(|definition| definition.domain == Domain::Air)
        };
        let (position, range) = if let Some(unit) = game.units.get(id) {
            if unit.owner != actor || unit.hp <= 0 || !is_aircraft(&unit.kind) {
                return None;
            }
            (Some(unit.plot), stock_range(rules, game, id)?)
        } else {
            let unit = game
                .units
                .unplaced(id)
                .filter(|unit| unit.owner == actor && unit.hp() > 0 && is_aircraft(&unit.kind))?;
            let movement = crate::query::unplaced_movement_allowance(rules, game, id, unit);
            (None, (movement.quarters() / 2) as u32)
        };
        Some(Self {
            rules,
            game,
            actor,
            player,
            position,
            current: game.systems.air.aircraft.get(&id),
            origin,
            excluded: None,
            range,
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
        (self.position != Some(plot) || self.intercepting())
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
        stock_airstrip_occupation_plot(self.rules, self.game, self.actor, |plot| {
            self.game.board.get(plot)
        })
        .is_some_and(|plot| stock_occupied(self.rules, self.game, self.actor, plot))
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
            .filter(|_| {
                tile.district
                    .and_then(|id| self.game.districts.get(id))
                    .filter(|district| district.kind == DistrictKind::CityCenter)
                    .is_none_or(crate::production::district_operational)
            })
            .map(Base::City)
            .or_else(|| tile.district.map(Base::Aerodrome));
        // A forced Rebase without an origin plot binds to the district using
        // the candidate search's occupation test at the departing base.
        if let Some(base) = district
            && has_room(base)
            && (self.position.is_none() || !stock_occupied(self.rules, self.game, self.actor, plot))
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

pub(super) fn unplaced_landing(
    rules: &Ruleset,
    game: &Game,
    registration: &UnplacedUnit,
    plot: PlotId,
) -> bool {
    let unit = Unit {
        owner: registration.owner,
        kind: registration.kind.clone(),
        plot,
        ..Unit::default()
    };
    let definition = rules.units.get_kind(&unit.kind).unwrap();
    crate::diplomacy::border_expulsion::stock_direct_unit_placement(rules, game, &unit, definition)
        .is_some()
}

pub(super) fn stock_occupied(rules: &Ruleset, game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    game.units.iter().any(|(id, unit)| {
        unit.plot == plot
            && hostile_occupant(game, actor, unit)
            && !deployed(game, id)
            && rules
                .units
                .get_kind(&unit.kind)
                .is_some_and(|def| def.melee > 0 || def.ranged > 0 || def.bombard > 0)
    })
}
