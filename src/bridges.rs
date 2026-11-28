//! Completed bridges retain raw Coast terrain. Custom bridges have directional decks.
use crate::model::WonderKind;
use crate::{
    hex::HexGeometry,
    ids::*,
    model::*,
    rules::{Domain, Ruleset},
};

const GOLDEN_GATE: WonderKind = WonderKind::GoldenGateBridge;

#[derive(Clone, Copy, Default)]
enum Deck {
    #[default]
    None,
    GoldenGate,
    Directional([PlotId; 2]),
}

impl Deck {
    fn new(rules: &Ruleset, geometry: HexGeometry, plot: PlotId, site: &WonderSite) -> Self {
        if let Some(ends) = site_endpoints(rules, geometry, plot, site) {
            if site.kind == GOLDEN_GATE {
                Self::GoldenGate
            } else {
                Self::Directional(ends)
            }
        } else {
            Self::None
        }
    }

    fn connects(
        self,
        geometry: HexGeometry,
        from: PlotId,
        to: PlotId,
        tile: Option<&Plot>,
    ) -> bool {
        tile.is_some_and(crate::query::is_passable_land)
            && match self {
                Self::None => false,
                Self::GoldenGate => geometry.distance(from, to) == Some(1),
                Self::Directional(ends) => ends.contains(&to),
            }
    }
}

/// The bridge properties of a local step, before unit capability and occupancy checks.
#[derive(Clone, Copy, Default)]
pub(crate) struct Step {
    from: Deck,
    to: Deck,
    from_water: bool,
    land_edge: bool,
}

impl Step {
    pub(crate) fn land_edge(self) -> bool {
        self.land_edge
    }

    pub(crate) fn stock(self) -> bool {
        self.stock_source() || self.stock_destination()
    }

    pub(crate) fn stock_source(self) -> bool {
        matches!(self.from, Deck::GoldenGate)
    }

    pub(crate) fn stock_destination(self) -> bool {
        matches!(self.to, Deck::GoldenGate)
    }

    pub(crate) fn water_approach_to_stock(self) -> bool {
        self.from_water && self.stock_destination()
    }

    pub(crate) fn directional_source(self, embarked: bool) -> bool {
        !embarked && !self.stock() && matches!(self.from, Deck::Directional(_))
    }

    pub(crate) fn directional_connection(self, embarked: bool) -> bool {
        !embarked && !self.stock() && self.land_edge
    }

    pub(crate) fn dry_exit_allowed(self, can_embark: bool, embarked: bool) -> bool {
        if self.stock_source() {
            can_embark
        } else {
            !self.directional_source(embarked) || self.directional_connection(embarked)
        }
    }

    pub(crate) fn land_arrives_embarked(self, embarked: bool, to_water: bool) -> bool {
        to_water && !self.stock_destination() && !self.directional_connection(embarked)
    }

    pub(crate) fn cliff_surfaces(
        self,
        embarked: bool,
        from_water: bool,
        to_water: bool,
    ) -> (bool, bool) {
        (
            from_water && !self.directional_source(embarked),
            to_water && !self.directional_connection(embarked),
        )
    }

    pub(crate) fn cliff_bypass(self, from: Option<&Plot>, to: Option<&Plot>) -> Option<bool> {
        self.stock().then(|| {
            [from, to]
                .into_iter()
                .flatten()
                .any(|tile| tile.city.is_some())
        })
    }
}

pub fn is_bridge(rules: &Ruleset, kind: WonderKind) -> bool {
    rules
        .wonders
        .get(kind)
        .is_some_and(crate::rules::WonderDef::has_bridge_layout)
}
pub fn endpoints(geometry: HexGeometry, plot: PlotId, axis: u8) -> Option<[PlotId; 2]> {
    if axis >= 3 {
        return None;
    }
    let h = geometry.hex(plot)?;
    Some([
        geometry.id_at(h.neighbor(axis as usize))?,
        geometry.id_at(h.neighbor(axis as usize + 3))?,
    ])
}
/// None means neighboring terrain is undisclosed. Both arcs need a water bank.
pub fn axes(
    geometry: HexGeometry,
    plot: PlotId,
    tile: impl Fn(PlotId) -> Option<Plot>,
) -> Option<Vec<u8>> {
    if tile(plot)?.terrain != Terrain::Coast {
        return Some(vec![]);
    }
    let h = geometry.hex(plot)?;
    let mut neighbors = Vec::new();
    for d in 0..6 {
        let Some(id) = geometry.id_at(h.neighbor(d)) else {
            return Some(vec![]);
        };
        neighbors.push(tile(id)?);
    }
    Some(
        (0..3)
            .filter(|&a| {
                crate::query::is_passable_land(&neighbors[a])
                    && crate::query::is_passable_land(&neighbors[a + 3])
                    && (1..3).any(|d| crate::query::is_water(&neighbors[(a + d) % 6]))
                    && (4..6).any(|d| crate::query::is_water(&neighbors[(a + d) % 6]))
            })
            .map(|a| a as u8)
            .collect(),
    )
}
pub(crate) struct PlacementAxes {
    /// Pairs that qualify in every completion of the disclosed terrain.
    pub(crate) certain: Vec<u8>,
    /// Pairs that qualify in at least one completion of the disclosed terrain.
    pub(crate) possible: Vec<u8>,
}

pub(crate) enum GoldenGateNeighbor {
    Shallow,
    Bank,
    Other,
}

pub(crate) fn golden_gate_axes(
    geometry: HexGeometry,
    plot: PlotId,
    neighbor: impl Fn(PlotId) -> Option<GoldenGateNeighbor>,
) -> PlacementAxes {
    let mut axes = PlacementAxes {
        certain: Vec::new(),
        possible: Vec::new(),
    };
    let Some(center) = geometry.hex(plot) else {
        return axes;
    };
    let neighbors: [Option<PlotId>; 6] =
        std::array::from_fn(|direction| geometry.id_at(center.neighbor(direction)));
    let mut present = 0;
    let mut shallow = 0;
    let mut banks = 0;
    let mut unknown = [0; 6];
    for (direction, id) in neighbors.iter().copied().enumerate() {
        let Some(id) = id else { continue };
        let bit = 1 << direction;
        present |= bit;
        // A wrapped alias of the center must satisfy the Coast placement rule.
        if id == plot {
            shallow |= bit;
            continue;
        }
        match neighbor(id) {
            Some(GoldenGateNeighbor::Shallow) => shallow |= bit,
            Some(GoldenGateNeighbor::Bank) => banks |= bit,
            Some(GoldenGateNeighbor::Other) => {}
            None => {
                // Directions referring to the same wrapped plot share an assignment.
                let first = neighbors
                    .iter()
                    .position(|other| *other == Some(id))
                    .unwrap();
                unknown[first] |= bit;
            }
        }
    }

    let mut assignments = [0; 64];
    let mut count = 1;
    let mut unknown_banks = 0;
    for mask in unknown.into_iter().filter(|&mask| mask != 0) {
        for i in 0..count {
            assignments[count + i] = assignments[i] | mask;
        }
        count *= 2;
        unknown_banks |= mask;
    }
    let mut certain = opposite_pairs(banks);
    let mut possible = 0;
    for extra_shallow in assignments.into_iter().take(count) {
        if golden_gate_transitions(present, shallow | extra_shallow) {
            // A non-shallow unknown plot may be passable land or impassable.
            possible |= opposite_pairs(banks | (unknown_banks & !extra_shallow));
        } else {
            certain = 0;
        }
    }
    axes.certain
        .extend((0..3).filter(|axis| certain & (1 << axis) != 0));
    axes.possible
        .extend((0..3).filter(|axis| possible & (1 << axis) != 0));
    axes
}

fn opposite_pairs(land_banks: u8) -> u8 {
    land_banks & (land_banks >> 3)
}

fn golden_gate_transitions(present: u8, shallow: u8) -> bool {
    const DIRECTION_ORDER: [usize; 6] = [5, 0, 1, 2, 3, 4];
    let mut previous_shallow = false;
    let mut transitions = 0;
    for (index, direction) in DIRECTION_ORDER.into_iter().enumerate() {
        let bit = 1 << direction;
        if present & bit != 0 {
            let is_shallow = shallow & bit != 0;
            if index != 0 && is_shallow != previous_shallow {
                transitions += 1;
            }
            previous_shallow = is_shallow;
        }
    }
    matches!(transitions, 3 | 4)
}

fn site_endpoints(
    rules: &Ruleset,
    geometry: HexGeometry,
    plot: PlotId,
    site: &WonderSite,
) -> Option<[PlotId; 2]> {
    if site.status != crate::production::ConstructionStatus::Complete
        || !is_bridge(rules, site.kind)
    {
        return None;
    }
    let WonderLayout::Bridge { axis } = site.layout else {
        return None;
    };
    endpoints(geometry, plot, axis)
}
pub fn deck(rules: &Ruleset, game: &Game, plot: PlotId) -> bool {
    game.world.wonder_sites.get(&plot).is_some_and(|site| {
        site_endpoints(rules, game.board.geometry(), plot, site).is_some()
            && game.board.get(plot).is_some_and(|p| {
                p.terrain == Terrain::Coast && p.wonder.as_ref() == Some(&site.kind)
            })
            && game.world.wonders.get(&site.kind) == Some(&site.city)
    })
}
pub(crate) fn stock_deck(rules: &Ruleset, game: &Game, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .is_some_and(|tile| tile.wonder == Some(GOLDEN_GATE))
        && deck(rules, game, plot)
}

pub fn land_edge(rules: &Ruleset, game: &Game, from: PlotId, to: PlotId) -> bool {
    step(rules, game, from, to).land_edge
}

pub(crate) fn step(rules: &Ruleset, game: &Game, from: PlotId, to: PlotId) -> Step {
    disclosed_step(
        rules,
        game.board.geometry(),
        from,
        to,
        |plot| game.board.get(plot),
        |plot| {
            game.world
                .wonder_sites
                .get(&plot)
                .filter(|site| game.world.wonders.get(&site.kind) == Some(&site.city))
        },
    )
}

pub(crate) fn disclosed_step<'a>(
    rules: &Ruleset,
    geometry: HexGeometry,
    from: PlotId,
    to: PlotId,
    tile: impl Fn(PlotId) -> Option<&'a Plot>,
    site: impl Fn(PlotId) -> Option<&'a WonderSite>,
) -> Step {
    let deck_at = |plot| {
        site(plot)
            .filter(|site| {
                tile(plot).is_some_and(|tile| {
                    tile.terrain == Terrain::Coast && tile.wonder.as_ref() == Some(&site.kind)
                })
            })
            .map_or(Deck::None, |site| Deck::new(rules, geometry, plot, site))
    };
    let from_deck = deck_at(from);
    let to_deck = deck_at(to);
    Step {
        from: from_deck,
        to: to_deck,
        from_water: tile(from).is_some_and(crate::query::is_water),
        land_edge: from_deck.connects(geometry, from, to, tile(to))
            || to_deck.connects(geometry, to, from, tile(from)),
    }
}
/// Fog admission consumes remembered tiles and only owned/currently visible
/// physical layouts. Resolution rechecks the actual connection afterward.
pub(crate) fn known_step(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: PlotId,
    to: PlotId,
) -> Step {
    let Some(player) = game.players.get(actor) else {
        return Step::default();
    };
    disclosed_step(
        rules,
        game.board.geometry(),
        from,
        to,
        |plot| player.known_plots.get(&plot),
        |plot| {
            game.world.wonder_sites.get(&plot).filter(|site| {
                player.visible.contains(&plot)
                    || game.cities.get(site.city).is_some_and(|c| c.owner == actor)
            })
        },
    )
}
pub fn embarked_after(rules: &Ruleset, game: &Game, unit: &Unit, to: PlotId) -> bool {
    let Some(definition) = rules.units.get(unit.kind.as_str()) else {
        return false;
    };
    definition.domain == Domain::Land
        && step(rules, game, unit.plot, to).land_arrives_embarked(
            unit.embarked,
            game.board.get(to).is_some_and(crate::query::is_water),
        )
}

/// Whether the destination surface requires a Land unit to embark.
pub(crate) fn embarked_on(domain: Domain, water: bool, on_deck: impl FnOnce() -> bool) -> bool {
    domain == Domain::Land && water && !on_deck()
}

/// Normalize legacy movement states while preserving historical sightings.
pub(crate) fn normalize_legacy_embarkation(rules: &Ruleset, game: &mut Game) {
    let golden_gate = game
        .world
        .wonder_sites
        .keys()
        .copied()
        .find(|&plot| stock_deck(rules, game, plot));
    let repaired: Vec<_> = game
        .units
        .iter()
        .filter_map(|(id, unit)| {
            if rules.units.get(unit.kind.as_str())?.domain != Domain::Land {
                return None;
            }
            let embarked = if Some(unit.plot) == golden_gate {
                false
            } else if unit.kind == "giant_death_robot" && !unit.embarked {
                game.board
                    .get(unit.plot)
                    .is_some_and(crate::query::is_water)
                    && !deck(rules, game, unit.plot)
            } else {
                return None;
            };
            (embarked != unit.embarked).then_some((id, unit.plot, embarked))
        })
        .collect();
    for &(id, _, embarked) in &repaired {
        game.units.get_mut(id).unwrap().embarked = embarked;
    }
    if !repaired.is_empty() {
        game.systems
            .entity_knowledge
            .correct_current_embarkation(&repaired);
    }
    if let Some(plot) = golden_gate {
        crate::culture::clear_land_person_embarkation(game, plot);
    }
}

pub(crate) fn complete(game: &mut Game, plot: PlotId, axis: u8, kind: WonderKind) {
    if kind == GOLDEN_GATE {
        complete_golden_gate(game, plot);
        return;
    }
    for end in endpoints(game.board.geometry(), plot, axis).expect("admitted bridge axis") {
        let p = game.board.get_mut(end).unwrap();
        if crate::query::is_passable_land(p) {
            p.upgrade_route(crate::RouteTier::Modern);
        }
    }
}

fn complete_golden_gate(game: &mut Game, plot: PlotId) {
    use crate::{RouteTier, geography, query};

    // The completed bridge is Land for this grant, although its terrain is Coast.
    for at in std::iter::once(plot).chain(game.board.neighbors(plot)) {
        let tile = game.board.get(at).unwrap();
        if tile.road < RouteTier::Modern
            && (query::is_passable_land(tile) || at == plot && tile.terrain == Terrain::Coast)
            && geography::passable(game, at)
        {
            let tile = game.board.get_mut(at).unwrap();
            tile.road = RouteTier::Modern;
            tile.route_pillaged = false;
        }
    }

    // Clear the inward-facing cliffs of each opposite pair of raw land banks.
    for axis in 0..3 {
        if let Some(banks) = endpoints(game.board.geometry(), plot, axis)
            && banks.iter().all(|&bank| {
                game.board
                    .get(bank)
                    .is_some_and(|tile| !query::is_water(tile))
            })
        {
            for bank in banks {
                game.board.set_cliff(bank, plot, false);
            }
        }
    }
}

pub(crate) fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (&plot, site) in &game.world.wonder_sites {
        match site.layout {
            WonderLayout::Bridge { axis }
                if !is_bridge(rules, site.kind)
                    || endpoints(game.board.geometry(), plot, axis).is_none() =>
            {
                return Err("invalid bridge layout".into());
            }
            WonderLayout::Bridge { .. } => {}
            _ if is_bridge(rules, site.kind) => return Err("bridge lacks physical axis".into()),
            _ => {}
        }
    }
    for (i, p) in game.board.plots.iter().enumerate() {
        if p.wonder.as_ref().is_some_and(|k| is_bridge(rules, *k))
            && !deck(rules, game, PlotId(i as u32))
        {
            return Err("completed bridge lacks physical site".into());
        }
    }
    Ok(())
}

pub(crate) fn disclosed_deck(
    rules: &Ruleset,
    tile: Option<&Plot>,
    site: Option<&WonderSite>,
) -> bool {
    site.zip(tile).is_some_and(|(site, tile)| {
        site.status == crate::production::ConstructionStatus::Complete
            && is_bridge(rules, site.kind)
            && matches!(site.layout, WonderLayout::Bridge { .. })
            && tile.wonder.as_ref() == Some(&site.kind)
            && tile.terrain == Terrain::Coast
    })
}
pub fn deck_unit(rules: &Ruleset, kind: &str, embarked: bool) -> bool {
    !embarked
        && rules
            .units
            .get(kind)
            .is_some_and(|d| d.domain == Domain::Land)
}

/// Profile policy for lost decking: preserve units as embarked passengers on
/// the water beneath it. This forced evacuation does not grant embark technology.
pub(crate) fn before_removal(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    if !game.world.wonder_sites.get(&plot).is_some_and(|s| {
        s.status == crate::production::ConstructionStatus::Complete
            && matches!(s.layout, WonderLayout::Bridge { .. })
    }) {
        return;
    }
    crate::culture::embark_people_at(game, plot);
    for (_, unit) in game.units.iter_mut() {
        if unit.plot == plot
            && rules
                .units
                .get(unit.kind.as_str())
                .is_some_and(|d| d.domain == Domain::Land)
        {
            unit.embarked = true;
        }
    }
}

#[cfg(test)]
mod traversal_tests {
    use super::*;

    #[test]
    fn identical_disclosed_facts_agree_without_exposing_hidden_layouts() {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, Default::default()).unwrap();
        let actor = game.active_player;
        let center = PlotId(game.board.width + 2);
        let ends = endpoints(game.board.geometry(), center, 0).unwrap();
        let site = WonderSite {
            city: CityId(999),
            kind: GOLDEN_GATE,
            layout: WonderLayout::Bridge { axis: 0 },
            status: crate::production::ConstructionStatus::Complete,
            admitted_feature: None,
        };
        *game.board.get_mut(center).unwrap() = Plot {
            terrain: Terrain::Coast,
            wonder: Some(site.kind),
            ..Default::default()
        };
        for end in ends {
            *game.board.get_mut(end).unwrap() = Plot::default();
        }
        game.world.wonders.insert(site.kind, site.city);
        game.world.wonder_sites.insert(center, site);
        let player = game.players.get_mut(actor).unwrap();
        for at in [center, ends[0], ends[1]] {
            player
                .known_plots
                .insert(at, game.board.get(at).unwrap().clone());
            player.visible.insert(at);
        }
        let deck_disclosed = |game: &Game| {
            crate::player_view::PlayerView::new(&rules, game)
                .unwrap()
                .movement_facts()
                .deck(&rules, center)
        };
        for end in ends {
            assert!(land_edge(&rules, &game, center, end));
            assert!(known_step(&rules, &game, actor, center, end).land_edge());
        }
        assert!(deck_disclosed(&game));
        // The NPC homeland quote and checked movement consume the same stock placement.
        let sea = game
            .board
            .neighbors(center)
            .into_iter()
            .find(|plot| !ends.contains(plot))
            .unwrap();
        game.board.get_mut(sea).unwrap().terrain = Terrain::Coast;
        let scout = game.units.insert(Unit {
            owner: actor,
            kind: "scout".into(),
            plot: sea,
            embarked: true,
            hp: 100,
            movement: crate::MovementPoints::from_whole(3),
            ..Default::default()
        });
        let (quote, landing) = crate::query::movement::quote_homeland_step(
            &rules,
            &game,
            scout,
            game.units.get(scout).unwrap(),
            center,
            &[],
        )
        .unwrap();
        assert!(landing.can_stop());
        assert_eq!(
            crate::query::movement_cost(&rules, &game, scout, center).unwrap(),
            crate::MovementPoints::ONE
        );
        assert_eq!(quote.remaining, crate::MovementPoints::from_whole(2));
        assert!(!quote.embarked);
        // Admission does not require the authoritative completion registry.
        game.world.wonders.clear();
        assert!(!land_edge(&rules, &game, center, ends[0]));
        assert!(known_step(&rules, &game, actor, center, ends[0]).land_edge());
        assert!(deck_disclosed(&game));
        game.players.get_mut(actor).unwrap().visible.remove(&center);
        for axis in [0, 1, 2] {
            game.world.wonder_sites.get_mut(&center).unwrap().layout =
                WonderLayout::Bridge { axis };
            assert!(!known_step(&rules, &game, actor, center, ends[0]).land_edge());
            assert!(!deck_disclosed(&game));
        }
    }
}
