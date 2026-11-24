use super::*;
use crate::MovementPoints;
use crate::environment::{HistoricMoment, historic_moment};

pub(crate) struct NaturalistPurchase {
    actor: PlayerId,
    cost: i32,
    authored_count: Option<u32>,
    plot: PlotId,
    movement: MovementPoints,
}

impl NaturalistPurchase {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        city: CityId,
    ) -> Result<Self, String> {
        let player = living_major(game, actor)?;
        if !owned(game, actor, city) || !player.civics.contains("conservation") {
            return Err(COMMAND_PREREQUISITES.into());
        }
        let cost =
            naturalist_cost_in_city(rules, game, actor, city).ok_or(COMMAND_PREREQUISITES)?;
        if !player.faith.can_afford(cost) {
            return Err(COMMAND_PREREQUISITES.into());
        }
        let authored_count = if rules.id == crate::content::STOCK_RULESET_ID {
            None
        } else {
            Some(
                purchased(game, actor)
                    .checked_add(1)
                    .ok_or(COMMAND_PREREQUISITES)?,
            )
        };
        let definition = rules.units.get("naturalist").ok_or(COMMAND_PREREQUISITES)?;
        let plot = crate::query::deployment_plot(rules, game, city, "naturalist")
            .ok_or(COMMAND_PREREQUISITES)?;
        Ok(Self {
            actor,
            cost,
            authored_count,
            plot,
            movement: MovementPoints::from_whole(definition.movement),
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        crate::formation_production::pricing::record_city_unit(
            rules,
            game,
            self.actor,
            "naturalist",
        );
        crate::lifecycle::create_unit(
            rules,
            game,
            Unit {
                owner: self.actor,
                kind: "naturalist".into(),
                plot: self.plot,
                hp: 100,
                movement: self.movement,
                charges: 1,
                ..Unit::default()
            },
        );
        game.players
            .get_mut(self.actor)
            .unwrap()
            .faith
            .spend(self.cost);
        if let Some(count) = self.authored_count {
            game.systems
                .culture
                .naturalists_purchased
                .insert(self.actor, count);
        }
        complete_action(rules, game)
    }
}

fn purchased(game: &Game, actor: PlayerId) -> u32 {
    game.systems
        .culture
        .naturalists_purchased
        .get(&actor)
        .copied()
        .unwrap_or(0)
}

/// Player-level price before discounts from a particular city.
pub fn naturalist_cost(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    if rules.id == crate::content::STOCK_RULESET_ID {
        return crate::query::stock_special_faith_unit_cost(
            rules,
            game,
            actor,
            None,
            "naturalist",
            0,
        )
        .unwrap_or_default();
    }
    purchase_price(rules, game, actor, purchased(game, actor))
}

pub(crate) fn naturalist_cost_in_city(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
) -> Option<i32> {
    if rules.id == crate::content::STOCK_RULESET_ID {
        crate::query::stock_special_faith_unit_cost(rules, game, actor, Some(city), "naturalist", 0)
    } else {
        Some(naturalist_cost(rules, game, actor))
    }
}

fn purchase_price(rules: &Ruleset, game: &Game, actor: PlayerId, count: u32) -> i32 {
    let base = 60000i32.saturating_add(count.min(100000) as i32 * 10000);
    let base = (i64::from(base) * i64::from(crate::environment::speed_percent(game)) / 100)
        .clamp(0, i64::from(i32::MAX)) as i32;
    let percent = 100 + crate::ordinary_content::land_unit_cost_increase(rules, game, actor);
    let base = (i64::from(base)
        * i64::from((100 - crate::government::purchase_discount(rules, game, actor, true)).max(0))
        / 100)
        .clamp(0, i64::from(i32::MAX)) as i32;
    (i64::from(base) * i64::from(percent) / 100).clamp(0, i64::from(i32::MAX)) as i32
}

pub(crate) struct ParkDesignation {
    actor: PlayerId,
    park: Park,
    unit: UnitId,
    retain_unit: bool,
}

pub(super) fn eligible_park_terrain(
    tile: &Plot,
    natural_wonder: bool,
    appeal: impl FnOnce() -> i16,
) -> bool {
    natural_wonder
        || tile.terrain == Terrain::Mountain
        || (!crate::query::is_water(tile) && appeal() >= 2)
}

impl ParkDesignation {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        unit: UnitId,
        city: CityId,
        plots: [PlotId; 4],
    ) -> Result<Self, String> {
        let player = living_major(game, actor)?;
        let territory = &game
            .cities
            .get(city)
            .filter(|city| city.owner == actor)
            .ok_or(COMMAND_PREREQUISITES)?
            .territory;
        if !player.civics.contains("conservation")
            || plots.iter().copied().collect::<BTreeSet<_>>().len() != 4
        {
            return Err(COMMAND_PREREQUISITES.into());
        }
        let unit_state = game.units.get(unit).ok_or(COMMAND_PREREQUISITES)?;
        let definition = rules
            .units
            .get(unit_state.kind.as_str())
            .filter(|definition| definition.can_create_national_park)
            .ok_or(COMMAND_PREREQUISITES)?;
        if unit_state.owner != actor
            || unit_state.charges == 0
            || unit_state.movement.is_empty()
            || !plots.contains(&unit_state.plot)
            || game
                .board
                .get(unit_state.plot)
                .is_some_and(crate::query::is_water)
            || !vertical(game, &plots)
            || !plots.iter().all(|plot| {
                territory.contains(plot)
                    && !crate::production::wonder_site_reserved(game, *plot)
                    && game.board.get(*plot).is_some_and(|tile| {
                        tile.owner == Some(actor)
                            && tile.improvement.is_none()
                            && tile.wonder.is_none()
                            && tile.city.is_none()
                            && tile.district.is_none()
                            && eligible_park_terrain(
                                tile,
                                crate::geography::natural_wonder_at(game, *plot).is_some(),
                                || crate::geography::appeal_value(game, *plot),
                            )
                    })
                    && !game
                        .systems
                        .culture
                        .parks
                        .iter()
                        .any(|park| park.plots.contains(plot))
            })
        {
            return Err(COMMAND_PREREQUISITES.into());
        }
        Ok(Self {
            actor,
            park: Park { city, plots },
            unit,
            retain_unit: definition.class != UnitClass::Civilian,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let moment = HistoricMoment::NationalPark {
            plot: self.park.plots[0],
        };
        if let Some(reference) = super::tourism::park_reference(&game.board, &self.park) {
            game.systems
                .culture
                .park_designators
                .insert(reference, self.actor);
        }
        game.systems.culture.parks.push(self.park);
        crate::diplomacy::opinion::on_national_park(game, self.actor);
        crate::research_boosts::mark(game, self.actor, crate::research_boosts::Source::Parks);
        historic_moment(game, self.actor, moment);
        if self.retain_unit {
            let unit = game.units.get_mut(self.unit).unwrap();
            unit.charges -= 1;
            unit.mark_activity();
            unit.movement = MovementPoints::ZERO;
        } else {
            consume_unit(rules, game, self.unit);
        }
        complete_action(rules, game)
    }
}

fn vertical(game: &Game, plots: &[PlotId; 4]) -> bool {
    // The two middle hexes share a horizontal edge, with one shared neighbor above and below.
    plots.iter().any(|&left| {
        park_diamond(game.board.geometry(), left)
            .is_some_and(|diamond| diamond.iter().all(|plot| plots.contains(plot)))
    })
}

pub(super) fn park_diamond(geometry: crate::hex::HexGeometry, left: PlotId) -> Option<[PlotId; 4]> {
    let hex = geometry.hex(left)?;
    Some([
        left,
        geometry.id_at(hex.neighbor(0))?,
        geometry.id_at(hex.neighbor(1))?,
        geometry.id_at(hex.neighbor(5))?,
    ])
}
