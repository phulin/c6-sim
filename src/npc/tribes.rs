use super::{CampKind, Game, PlayerId, PlayerKind, PlotId, Role, camps::nearby_horses};
use crate::{
    hex::Hex,
    ids::Id,
    model::{Key, Player, Plot},
    query::{is_navigable_water, is_passable_land, is_water},
    research::{
        ResearchKind,
        membership::{Domain as ResearchDomain, Domains, ResearchMembership},
    },
    rules::{Domain, Ruleset, UnitAcquisition, UnitClass, UnitDef},
    standard_rules::definition_order::{CIVICS, TECHNOLOGIES, entries},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt, sync::Arc};

const SMALL_AREA_LIMIT: usize = 15;
const COASTAL_NEIGHBORS: usize = 4;
const HORSE_RADIUS: i32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampTribeName {
    pub kind: CampKind,
    pub variant: CampTribeNameVariant,
}

impl fmt::Display for CampTribeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            CampKind::Land => "Melee",
            CampKind::Horse => "Cavalry",
            CampKind::Naval => "Naval",
        };
        write!(f, "{kind} Tribe {}", self.variant.ordinal())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u8)]
pub enum CampTribeNameVariant {
    One = 1,
    Two,
    Three,
    Four,
    Five,
    Six,
    Seven,
    Eight,
    Nine,
    Ten,
}

impl CampTribeNameVariant {
    const ORDER: [Self; 10] = {
        use CampTribeNameVariant::*;
        [One, Two, Three, Four, Five, Six, Seven, Eight, Nine, Ten]
    };

    pub const fn ordinal(self) -> u8 {
        self as u8
    }
}

/// The name assigned when this active Barbarian Outpost was placed automatically.
pub fn camp_tribe_name(game: &Game, plot: PlotId) -> Option<CampTribeName> {
    game.world.camps.get(&plot)?;
    let npc = &game.systems.npc;
    npc.camp_tribe_names
        .get(&npc.camp_history_index(plot)?)
        .copied()
}

pub(super) fn classify_stock(game: &Game, plot: PlotId) -> CampKind {
    let passable_land =
        |id, tile: &Plot| is_passable_land(tile) && crate::geography::passable(game, id);
    if component_below(game, plot, SMALL_AREA_LIMIT, passable_land).is_some()
        || has_naval_coast(game, plot)
    {
        CampKind::Naval
    } else if nearby_horses(game, plot, HORSE_RADIUS, |tile| tile.owner.is_none()) {
        CampKind::Horse
    } else {
        CampKind::Land
    }
}

fn has_naval_coast(game: &Game, plot: PlotId) -> bool {
    let mut water = game.board.neighbors(plot).into_iter().filter(|&id| {
        game.board.get(id).is_some_and(is_navigable_water) && crate::geography::passable(game, id)
    });
    water.clone().count() >= COASTAL_NEIGHBORS
        && water.any(|id| !crate::geography::is_lake(game, id))
}

fn component_below(
    game: &Game,
    origin: PlotId,
    limit: usize,
    matches: impl Fn(PlotId, &Plot) -> bool,
) -> Option<BTreeSet<PlotId>> {
    if !game
        .board
        .get(origin)
        .is_some_and(|tile| matches(origin, tile))
    {
        return None;
    }
    let mut seen = BTreeSet::from([origin]);
    let mut pending = vec![origin];
    let mut neighbors = [PlotId(0); 6];
    while let Some(plot) = pending.pop() {
        for &id in game.board.neighbors_into(plot, &mut neighbors) {
            if game.board.get(id).is_some_and(|tile| matches(id, tile)) && seen.insert(id) {
                if seen.len() >= limit {
                    return None;
                }
                pending.push(id);
            }
        }
    }
    Some(seen)
}

pub(super) fn draw_name(game: &mut Game, kind: CampKind) -> CampTribeName {
    let history: Vec<_> = game
        .systems
        .npc
        .camp_tribe_names
        .values()
        .filter_map(|name| (name.kind == kind).then_some(name.variant))
        .collect();
    let mut pool: Vec<_> = CampTribeNameVariant::ORDER
        .into_iter()
        .filter(|variant| !history.contains(variant))
        .collect();
    if pool.is_empty() {
        let active: BTreeSet<_> = game
            .world
            .camps
            .keys()
            .filter_map(|&plot| camp_tribe_name(game, plot))
            .filter_map(|name| (name.kind == kind).then_some(name.variant))
            .collect();
        pool.extend(
            history
                .into_iter()
                .filter(|variant| !active.contains(variant)),
        );
    }
    let pool = if pool.is_empty() {
        &CampTribeNameVariant::ORDER[..]
    } else {
        &pool
    };
    let draw = game.rng.gameplay.below_u64(pool.len() as u64).unwrap() as usize;
    CampTribeName {
        kind,
        variant: pool[draw],
    }
}

pub(super) fn valid_history(game: &Game) -> bool {
    let npc = &game.systems.npc;
    npc.camp_tribe_names.keys().all(|&index| {
        npc.camp_history
            .get(index as usize)
            .is_some_and(|&plot| game.board.get(plot).is_some())
    }) && game
        .world
        .camps
        .iter()
        .all(|(&plot, camp)| camp_tribe_name(game, plot).is_none_or(|name| name.kind == camp.kind))
}

fn discover_research<'r, I: Copy, M>(
    definitions: impl Iterator<Item = (I, &'r Key)>,
    barbarian: &M,
    majors: &[M],
    is_free: impl Fn(I, &str) -> bool,
    completed: impl Fn(&M, I, &str) -> bool,
) -> Vec<&'r Key> {
    let threshold = majors.len().div_ceil(2).max(1);
    definitions
        .filter_map(|(id, key)| {
            (!completed(barbarian, id, key)
                && (is_free(id, key)
                    || majors
                        .iter()
                        .filter(|major| completed(major, id, key))
                        .take(threshold)
                        .count()
                        == threshold))
                .then_some(key)
        })
        .collect()
}

fn discover_compiled_research<'r, 'p, I: Id + 'p, const FREE: usize>(
    domain: &'r Arc<ResearchDomain<I>>,
    barbarian: &'p Player,
    majors: &[&'p Player],
    free: [&str; FREE],
    completions: impl Fn(&'p Player) -> &'p ResearchMembership<I>,
) -> Vec<&'r Key> {
    let barbarian = completions(barbarian).lookup(domain);
    let majors: Vec<_> = majors
        .iter()
        .map(|major| completions(major).lookup(domain))
        .collect();
    let free = free.map(|key| domain.id(key));
    discover_research(
        domain.entries(),
        &barbarian,
        &majors,
        |id, _| free.contains(&Some(id)),
        |set, id, key| set.contains(id, || key),
    )
}

/// Managed activations supply the domains compiled from these same immutable rules.
pub(super) fn synchronize_research(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    domains: Option<&Domains>,
) {
    const FREE_TECHNOLOGIES: [&str; 3] = ["sailing", "bronze_working", "shipbuilding"];
    let majors: Vec<_> = game
        .players
        .iter()
        .filter_map(|(_, player)| {
            (player.alive && player.kind == PlayerKind::Major).then_some(player)
        })
        .collect();
    let barbarian = game.players.get(owner).expect("living Barbarian player");
    let discovered = match domains {
        Some(domains) => [
            discover_compiled_research(
                &domains.technologies,
                barbarian,
                &majors,
                FREE_TECHNOLOGIES,
                |player| &player.technologies,
            ),
            discover_compiled_research(&domains.civics, barbarian, &majors, [], |player| {
                &player.civics
            }),
        ],
        None => ResearchKind::ALL.map(|kind| {
            discover_research(
                kind.definitions(rules).keys().map(|key| ((), key)),
                &barbarian,
                &majors,
                |(), key| kind == ResearchKind::Technology && FREE_TECHNOLOGIES.contains(&key),
                |player, (), key| kind.completed(player, key),
            )
        }),
    };
    for (kind, mut keys) in ResearchKind::ALL.into_iter().zip(discovered) {
        let order = if kind.is_civic() {
            CIVICS
        } else {
            TECHNOLOGIES
        };
        // Eligibility depends only on existing completions. Apply eligible grants in definition
        // order so each new Technology sees the earlier grants when it selects a successor.
        keys.sort_by_cached_key(|key| {
            order
                .iter()
                .position(|&stock_key| stock_key == key.as_str())
                .unwrap_or(order.len())
        });
        for key in keys {
            grant_research(rules, game, owner, kind, key);
        }
    }
}

fn grant_research(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    kind: ResearchKind,
    key: &str,
) {
    let barbarian = game.players.get_mut(owner).unwrap();
    kind.insert_completion(barbarian, key);
    // The first repeatable membership leaves existing work playable.
    if key != kind.repeatable_key() {
        kind.track_mut(barbarian).clear_completed(key);
    }
    if kind.is_civic() {
        let track = kind.track_mut(barbarian);
        if track.selected.as_deref() == Some(key) {
            track.selected = None;
        }
        // Barbarian Civic completion leaves no automatic successor. A legacy route has to
        // be replanned after a grant, so retain only its still-active selection.
        if track.selected.is_none()
            || track.queue.is_none()
            || track.destination.as_deref() == Some(key)
        {
            track.destination = None;
            track.queue = None;
        }
        return;
    }
    select_next_technology(rules, game, owner);
}

pub(super) fn queue_missing_technology(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    if game.players.get(owner).unwrap().research.selected.is_none() {
        select_next_technology(rules, game, owner);
    }
}

fn select_next_technology(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    let kind = ResearchKind::Technology;
    let barbarian = game.players.get(owner).unwrap();
    let candidates: Vec<_> = entries(&rules.technologies, TECHNOLOGIES)
        .map(|(key, _)| key.as_str())
        .filter(|key| {
            !kind.completed(barbarian, key) && kind.available(rules, game, barbarian, key)
        })
        .collect();
    let selected = game
        .rng
        .gameplay
        .below_u64(candidates.len() as u64)
        .map(|index| candidates[index as usize]);
    let track = kind.track_mut(game.players.get_mut(owner).unwrap());
    if selected.is_some() || track.selected.is_none() {
        track.replace_direct_selection(selected);
    }
}

pub(super) fn initial_unit<'a>(
    rules: &'a Ruleset,
    game: &Game,
    owner: PlayerId,
    kind: CampKind,
    role: Role,
) -> Option<(&'a str, &'a UnitDef)> {
    use UnitClass::*;
    let (class, keys): (_, &[_]) = match role {
        Role::Guardian => (
            AntiCavalry,
            &[
                "spearman",
                "pikeman",
                "pike_and_shot",
                "anti_tank_crew",
                "modern_at",
            ],
        ),
        Role::Scout { .. } if kind == CampKind::Naval => {
            (NavalMelee, &["galley", "caravel", "ironclad", "destroyer"])
        }
        Role::Scout { .. } => (Recon, &["scout", "skirmisher", "ranger", "spec_ops"]),
        Role::Raider { .. } => return None,
    };
    let barbarian = game.players.get(owner)?;
    // max_by_key keeps the last tie, so visit definitions in reverse order.
    keys.iter()
        .rev()
        .filter_map(|&key| rules.units.get(key).map(|def| (key, def)))
        .filter(|(key, def)| {
            def.class == class
                && def.acquisition == UnitAcquisition::Trainable
                && !rules.unique_content.contains_key(*key)
                && def
                    .requirements
                    .technology
                    .as_ref()
                    .is_none_or(|tech| barbarian.technologies.contains(tech.as_str()))
                && def
                    .requirements
                    .civic
                    .as_ref()
                    .is_none_or(|civic| barbarian.civics.contains(civic.as_str()))
        })
        .max_by_key(|(_, def)| def.melee)
}

/// Center, then the native six segments of each ring in order.
fn initial_sites(game: &Game, home: PlotId, radius: i32) -> impl Iterator<Item = PlotId> + use<> {
    const CORNERS: [(i32, i32); 6] = [(0, 1), (-1, 0), (1, -1), (0, -1), (1, 0), (-1, 1)];
    const STEPS: [(i32, i32); 6] = [(-1, 0), (1, -1), (0, 1), (1, 0), (-1, 1), (0, -1)];
    let geometry = game.board.geometry();
    let center = geometry.hex(home).expect("outpost on board");
    std::iter::once(home).chain((1..=radius).flat_map(move |ring| {
        CORNERS
            .into_iter()
            .zip(STEPS)
            .flat_map(move |((corner_q, corner_r), (step_q, step_r))| {
                (0..ring).filter_map(move |step| {
                    geometry.id_at(Hex {
                        q: center.q + ring * corner_q + step * step_q,
                        r: center.r + ring * corner_r + step * step_r,
                    })
                })
            })
    }))
}

pub(super) fn initial_unit_site(
    rules: &Ruleset,
    game: &Game,
    home: PlotId,
    owner: PlayerId,
    role: Role,
    unit: &UnitDef,
) -> Option<PlotId> {
    let radius = if role == Role::Guardian { 0 } else { 3 };
    unit_site(rules, game, owner, unit, initial_sites(game, home, radius))
}

pub(super) fn unit_site(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    unit: &UnitDef,
    candidates: impl Iterator<Item = PlotId>,
) -> Option<PlotId> {
    let barbarian = game.players.get(owner)?;
    let capabilities = crate::query::MovementCapabilities {
        domain: unit.domain,
        can_embark: false,
        can_enter_ocean: barbarian.technologies.contains("cartography"),
        archaeologist_borders: false,
    };
    let mut placements = candidates.filter(|&id| {
        game.board.get(id).is_some_and(|tile| {
            let passable_domain = match unit.domain {
                Domain::Land => is_passable_land(tile),
                Domain::Sea => is_navigable_water(tile),
                Domain::Air => false,
            };
            passable_domain
                && tile.district.is_none()
                && crate::geography::passable(game, id)
                && !game.units.iter().any(|(_, unit)| unit.plot == id)
        })
    });
    let valid_placement = |id| {
        game.board.get(id).is_some_and(|tile| {
            let territorial_entry = tile.owner.is_none_or(|controller| {
                controller == owner
                    || crate::systems::is_at_war(game, owner, controller)
                    || crate::diplomacy::has_open_borders(rules, game, controller, owner)
            });
            territorial_entry
                && tile.city.is_none()
                && is_water(tile) == (unit.domain == Domain::Sea)
                && crate::query::terrain_entry_allowed(&capabilities, tile)
                && crate::geography::passable(game, id)
                && !crate::fortifications::blocks_entry(game, owner, id)
        })
    };
    placements.find_map(|id| {
        if valid_placement(id) {
            return Some(id);
        }
        alternate_site(game, id, |target| {
            valid_placement(target)
                && (barbarian.discovered.contains(&target)
                    || barbarian.units.iter().any(|&observer| {
                        crate::visibility::unit_sight(rules, game, observer)
                            .is_some_and(|sight| sight.sees_plot(target))
                    }))
                && !alternate_occupied(rules, game, owner, unit, target)
        })
    })
}

fn alternate_occupied(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    unit: &UnitDef,
    target: PlotId,
) -> bool {
    game.units.iter().any(|(id, occupant)| {
        if occupant.plot != target || crate::trade::is_trader(occupant.kind.as_str()) {
            return false;
        }
        rules.units.get(occupant.kind.as_str()).is_none_or(|other| {
            if occupant.owner == owner {
                other.domain == unit.domain && other.formation_class() == unit.formation_class()
            } else {
                other.class != UnitClass::Religious && !crate::espionage::is_covert_unit(game, id)
            }
        })
    })
}

fn alternate_site(game: &Game, rejected: PlotId, valid: impl Fn(PlotId) -> bool) -> Option<PlotId> {
    const RADIUS: i32 = 2;
    let geometry = game.board.geometry();
    let center = geometry.hex(rejected)?;
    let candidates = (-RADIUS..=RADIUS).flat_map(|dq| {
        ((-RADIUS).max(-dq - RADIUS)..=RADIUS.min(-dq + RADIUS)).filter_map(move |dr| {
            geometry.id_at(Hex {
                q: center.q + dq,
                r: center.r + dr,
            })
        })
    });
    let mut valid = candidates
        .filter(|&id| id != rejected && valid(id))
        .peekable();
    valid.peek()?;

    let water = is_water(game.board.get(rejected)?);
    let area = component_below(game, rejected, usize::MAX, |id, tile| {
        let passable_domain = if water {
            is_navigable_water(tile)
        } else {
            is_passable_land(tile)
        };
        passable_domain && crate::geography::passable(game, id)
    })?;
    valid.min_by_key(|&id| {
        let distance = game.board.distance(rejected, id).unwrap();
        if area.contains(&id) {
            distance
        } else {
            distance * 3
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{CampTribeNameVariant::*, *};
    use crate::{
        hex::Board,
        model::{Feature, Player, Terrain, Unit},
        rng::Rng,
        setup::{GameConfig, new_game},
    };

    fn fixture(width: u32, height: u32, wrap_x: bool) -> (Ruleset, Game, PlayerId) {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        game.board = Board::new(width, height, wrap_x, Plot::default());
        game.systems.geography = Default::default();
        game.units = Default::default();
        let owner = game.players.insert(Player {
            kind: PlayerKind::Barbarian,
            alive: true,
            ..Player::default()
        });
        (rules, game, owner)
    }

    #[test]
    fn small_passable_area_precedes_unowned_horses_within_three_tiles() {
        let (_, mut game, _) = fixture(32, 1, false);
        let home = PlotId(0);
        game.board.plots[3].resource = Some("horses".into());
        game.board.plots[14].terrain = Terrain::Mountain;
        assert_eq!(classify_stock(&game, home), CampKind::Naval);

        game.board.plots[14].terrain = Terrain::Grassland;
        game.board.plots[15].terrain = Terrain::Mountain;
        assert_eq!(classify_stock(&game, home), CampKind::Horse);
        game.board.plots[3].owner = Some(PlayerId(0));
        assert_eq!(classify_stock(&game, home), CampKind::Land);
        game.board.plots[4].resource = Some("horses".into());
        assert_eq!(classify_stock(&game, home), CampKind::Land);

        game.board.plots[29].resource = Some("horses".into());
        assert_eq!(classify_stock(&game, home), CampKind::Land);
        game.board.wrap_x = true;
        assert_eq!(classify_stock(&game, home), CampKind::Horse);
    }

    #[test]
    fn coast_requires_four_open_neighbors_and_a_water_landmass_over_nine() {
        let (_, mut game, _) = fixture(11, 11, false);
        let home = PlotId(60);
        let neighbors = game.board.neighbors(home);
        let mut water: BTreeSet<_> = neighbors[..4].iter().copied().collect();
        while water.len() < 9 {
            let new = water
                .iter()
                .flat_map(|&id| game.board.neighbors(id))
                .find(|id| *id != home && !neighbors.contains(id) && !water.contains(id))
                .unwrap();
            water.insert(new);
        }
        for &id in &water {
            game.board.get_mut(id).unwrap().terrain = Terrain::Coast;
        }
        game.board.get_mut(neighbors[1]).unwrap().terrain = Terrain::Ocean;
        assert_eq!(classify_stock(&game, home), CampKind::Land);

        let tenth = water
            .iter()
            .flat_map(|&id| game.board.neighbors(id))
            .find(|id| *id != home && !neighbors.contains(id) && !water.contains(id))
            .unwrap();
        let tile = game.board.get_mut(tenth).unwrap();
        tile.terrain = Terrain::Ocean;
        tile.feature = Some(Feature::Ice);
        assert_eq!(classify_stock(&game, home), CampKind::Naval);

        game.board.get_mut(neighbors[0]).unwrap().feature = Some(Feature::Ice);
        assert_eq!(classify_stock(&game, home), CampKind::Land);
    }

    fn record_name(game: &mut Game, plot: PlotId, kind: CampKind, variant: CampTribeNameVariant) {
        let npc = &mut game.systems.npc;
        let index = npc.camp_history.len() as u32;
        npc.camp_history.push(plot);
        npc.camp_tribe_names
            .insert(index, CampTribeName { kind, variant });
    }

    fn assert_draw(game: &mut Game, seed: u64, kind: CampKind, pool: &[CampTribeNameVariant]) {
        game.rng.gameplay = Rng::stock_gameplay(seed);
        let mut expected = game.rng.gameplay.clone();
        let index = expected.below(pool.len() as u32).unwrap() as usize;
        assert_eq!(
            draw_name(game, kind),
            CampTribeName {
                kind,
                variant: pool[index],
            }
        );
        assert_eq!(game.rng.gameplay, expected);
    }

    #[test]
    fn tribe_reuse_keeps_history_order_duplicates_and_active_exclusion() {
        let (_, mut game, _) = fixture(32, 1, false);
        let kind = CampKind::Land;
        record_name(&mut game, PlotId(0), kind, Nine);
        record_name(&mut game, PlotId(1), CampKind::Horse, One);
        assert_draw(
            &mut game,
            2,
            kind,
            &[One, Two, Three, Four, Five, Six, Seven, Eight, Ten],
        );
        for (i, variant) in ORDER_EXCEPT_NINE_AND_TEN.into_iter().enumerate() {
            let plot = PlotId(i as u32 + 2);
            record_name(&mut game, plot, kind, variant);
            if variant != Four {
                game.world.camps.insert(plot, super::super::Camp::default());
            }
        }
        assert_draw(&mut game, 2, kind, &[Ten]);
        record_name(&mut game, PlotId(10), kind, Ten);
        game.world
            .camps
            .insert(PlotId(10), super::super::Camp::default());
        record_name(&mut game, PlotId(11), kind, Nine);
        for seed in 1..=8 {
            assert_draw(&mut game, seed, kind, &[Nine, Four, Nine]);
        }

        game.world
            .camps
            .insert(PlotId(11), super::super::Camp::default());
        assert_draw(&mut game, 2, kind, &[Four]);
        game.world
            .camps
            .insert(PlotId(5), super::super::Camp::default());
        assert_draw(&mut game, 2, kind, &CampTribeNameVariant::ORDER);
    }

    const ORDER_EXCEPT_NINE_AND_TEN: [CampTribeNameVariant; 8] =
        [One, Two, Three, Four, Five, Six, Seven, Eight];

    #[test]
    fn cleared_names_survive_save_and_authored_placement_has_no_name_draw() {
        let (_, mut game, _) = fixture(32, 1, false);
        let home = PlotId(3);
        let kind = CampKind::Land;
        record_name(&mut game, home, kind, Nine);
        game.world.camps.insert(home, super::super::Camp::default());
        let name = camp_tribe_name(&game, home).unwrap();
        assert_eq!(name.to_string(), "Melee Tribe 9");
        assert!(super::super::remove_camp(&mut game, home));
        assert_eq!(camp_tribe_name(&game, home), None);
        let encoded = serde_json::to_string(&game.systems.npc).unwrap();
        game.systems.npc = serde_json::from_str(&encoded).unwrap();
        let rng_before = game.rng.clone();
        super::super::place_camp(&mut game, home).unwrap();
        assert_eq!(camp_tribe_name(&game, home), None);
        assert_eq!(game.rng, rng_before);
        assert_eq!(game.systems.npc.camp_history, [home, home]);
        assert_eq!(game.systems.npc.camp_tribe_names.get(&0), Some(&name));
        assert!(valid_history(&game));

        let mut legacy = serde_json::to_value(&game.systems.npc).unwrap();
        legacy.as_object_mut().unwrap().remove("camp_tribe_names");
        game.systems.npc = serde_json::from_value(legacy).unwrap();
        assert_eq!(camp_tribe_name(&game, home), None);
        assert!(valid_history(&game));
    }

    #[test]
    fn opening_stock_grants_select_each_successor_in_definition_order() {
        let (rules, mut game, barbarian) = fixture(32, 1, false);
        let starting_rng = Rng::stock_gameplay(0xa12c7558);
        game.rng.gameplay = starting_rng.clone();
        let track = &mut game.players.get_mut(barbarian).unwrap().research;
        track.selected = Some("mining".into());
        track.destination = Some("masonry".into());
        track.queue = Some(vec!["masonry".into()]);
        track.investments.insert("mining".into(), 100);
        let initial = game.clone();
        let mut expected_rng = starting_rng;
        let kind = ResearchKind::Technology;
        for (granted, bound, ticket, selected) in [
            ("sailing", 5, 1, "animal_husbandry"),
            ("bronze_working", 6, 3, "astrology"),
            ("shipbuilding", 5, 2, "mining"),
        ] {
            assert_eq!(expected_rng.below(bound), Some(ticket));
            grant_research(&rules, &mut game, barbarian, kind, granted);
            let player = game.players.get(barbarian).unwrap();
            assert_eq!(player.research.selected.as_deref(), Some(selected));
            assert!(player.research.destination.is_none());
            assert!(player.research.queue.is_none());
            assert_eq!(player.research.invested("mining"), 100);
            assert!(!player.technologies.contains(selected));
            assert_eq!(game.rng.gameplay, expected_rng);
        }
        assert_eq!(game.rng.gameplay, Rng::stock_gameplay(0x8d97bf17));

        let mut synchronized = initial;
        synchronize_research(&rules, &mut synchronized, barbarian, None);
        assert_eq!(
            serde_json::to_value(&synchronized).unwrap(),
            serde_json::to_value(&game).unwrap()
        );
        synchronize_research(&rules, &mut synchronized, barbarian, None);
        assert_eq!(
            serde_json::to_value(&synchronized).unwrap(),
            serde_json::to_value(&game).unwrap()
        );
    }

    #[test]
    fn opening_grants_in_definition_order_skip_rng_when_no_successor_is_available() {
        let (mut rules, mut game, barbarian) = fixture(32, 1, false);
        rules
            .technologies
            .retain(|key, _| ["sailing", "bronze_working"].contains(&key.as_str()));
        let rng = game.rng.clone();
        synchronize_research(&rules, &mut game, barbarian, None);
        let player = game.players.get(barbarian).unwrap();
        assert!(player.technologies.contains("sailing"));
        assert!(player.technologies.contains("bronze_working"));
        assert!(player.research.selected.is_none());
        assert_eq!(game.rng, rng);
    }

    #[test]
    fn activation_selects_a_technology_if_the_completed_opening_grants_left_no_selection() {
        let (rules, mut game, barbarian) = fixture(32, 1, false);
        synchronize_research(&rules, &mut game, barbarian, None);
        game.players.get_mut(barbarian).unwrap().research.selected = None;
        game.rng.gameplay = Rng::stock_gameplay(0xa12c7558);
        let rng_before = game.rng.gameplay.clone();
        let mut rng_after = rng_before.clone();
        assert_eq!(rng_after.below(5), Some(1));

        let mut managed = game.clone();
        assert!(super::super::begin_scout_activation(&rules, &mut managed, None).is_empty());
        assert_eq!(managed.rng.gameplay, rng_before);
        super::super::finish_scout_activation(&rules, &mut managed);
        assert!(super::super::on_round(&rules, &mut game).is_empty());
        for mut game in [game, managed] {
            assert_eq!(game.rng.gameplay, rng_after);
            let player = game.players.get(barbarian).unwrap();
            assert_eq!(
                player.research.selected.as_deref(),
                Some("animal_husbandry")
            );
            assert!(super::super::on_round(&rules, &mut game).is_empty());
            assert_eq!(game.rng.gameplay, rng_after);
        }
    }

    #[test]
    fn every_stock_activation_syncs_research_and_initial_units_use_known_prerequisites() {
        let (rules, mut game, barbarian) = fixture(32, 1, false);
        let majors: Vec<_> = game
            .players
            .iter()
            .filter_map(|(id, player)| (player.kind == PlayerKind::Major).then_some(id))
            .collect();
        assert!(majors.len() > 2);
        assert!(!game.systems.npc.spawn_new_camps);
        game.rng.gameplay = Rng::stock_gameplay(0xa12c7558);
        assert!(super::super::on_round(&rules, &mut game).is_empty());
        assert_eq!(game.rng.gameplay, Rng::stock_gameplay(0x8d97bf17));
        for &major in &majors[..majors.len().div_ceil(2)] {
            let player = game.players.get_mut(major).unwrap();
            player.technologies.insert("steam_power".into());
            player.civics.insert("code_of_laws".into());
        }
        game.players
            .get_mut(majors[0])
            .unwrap()
            .technologies
            .insert("combined_arms".into());
        let mut expected_rng = game.rng.clone();
        let chosen = expected_rng.gameplay.below(6).unwrap() as usize;
        let candidates = [
            "pottery",
            "animal_husbandry",
            "mining",
            "astrology",
            "iron_working",
            "electricity",
        ];
        let expected_era = game.players.get(barbarian).unwrap().era;
        assert!(super::super::on_round(&rules, &mut game).is_empty());
        let player = game.players.get(barbarian).unwrap();
        for technology in ["sailing", "bronze_working", "shipbuilding", "steam_power"] {
            assert!(player.technologies.contains(technology));
        }
        assert!(player.civics.contains("code_of_laws"));
        assert!(player.civic_research.selected.is_none());
        assert_eq!(
            player.research.selected.as_deref(),
            Some(candidates[chosen])
        );
        assert!(!player.technologies.contains("combined_arms"));
        assert_eq!(player.era, expected_era);
        assert!(game.flow.pending_events.is_empty());
        assert_eq!(game.rng, expected_rng);
        assert_eq!(
            initial_unit(
                &rules,
                &game,
                barbarian,
                CampKind::Naval,
                Role::Scout { report: None }
            )
            .map(|(key, _)| key),
            Some("ironclad"),
        );
        assert!(super::super::on_round(&rules, &mut game).is_empty());
        assert_eq!(game.rng, expected_rng);
    }

    #[test]
    fn stock_barbarian_policy_leaves_research_to_activation() {
        use crate::{
            engine::{Command, Simulator},
            policy::{NpcPolicy, Policy},
        };

        let (rules, mut game, barbarian) = fixture(32, 1, false);
        game.active_player = barbarian;
        game.rng.gameplay = Rng::stock_gameplay(0xa12c7558);
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let mut policy = NpcPolicy::new(3);
        let view = sim.player_view().unwrap();
        assert_eq!(policy.choose_view(&view).unwrap(), Some(Command::EndTurn));

        synchronize_research(&sim.rules, &mut sim.game, barbarian, None);
        let mut policy = NpcPolicy::new(3);
        assert_eq!(
            policy.choose_view(&sim.player_view().unwrap()).unwrap(),
            Some(Command::EndTurn)
        );
        let player = sim.game.players.get(barbarian).unwrap();
        assert_eq!(player.research.selected.as_deref(), Some("mining"));
        assert!(player.civic_research.selected.is_none());
    }

    #[test]
    fn compiled_stock_synchronization_matches_standalone_with_edited_definitions() {
        use crate::research::planning::Compiled;

        for alive_majors in [2, 3] {
            let (mut rules, mut game, barbarian) = fixture(32, 1, false);
            let foreign_rules = rules.clone();
            let authored_technology = "authored_shared_technology";
            rules.technologies.remove("shipbuilding").unwrap();
            rules.technologies.insert(
                authored_technology.into(),
                rules.technologies["steam_power"].clone(),
            );

            for (index, (_, major)) in game
                .players
                .iter_mut()
                .filter(|(_, player)| player.kind == PlayerKind::Major)
                .enumerate()
            {
                major.alive = index < alive_majors;
                // Only one living major has these completions.
                if index == 0 || !major.alive {
                    major.technologies.insert(authored_technology.into());
                    major.civics.insert("code_of_laws".into());
                }
                for kind in ResearchKind::ALL {
                    kind.insert_completion(major, kind.repeatable_key());
                    kind.insert_completion(major, "undefined_progress");
                }
                major.technologies.insert("shipbuilding".into());
            }
            let player = game.players.get_mut(barbarian).unwrap();
            for kind in ResearchKind::ALL {
                let investments = &mut kind.track_mut(player).investments;
                investments.insert(kind.repeatable_key().into(), 100);
                investments.insert("undefined_progress".into(), 200);
            }

            let compiled = Compiled::new(&rules, &game);
            let foreign = Compiled::new(&foreign_rules, &game);
            let domains = compiled.domains();
            let mut standalone = game.clone();
            let events = crate::npc::on_round(&rules, &mut standalone);
            assert!(events.is_empty());
            let expected = serde_json::to_value(&standalone).unwrap();
            for binding in [None, Some(&compiled), Some(&foreign)] {
                let mut managed = game.clone();
                if let Some(binding) = binding {
                    binding.bind_membership(&mut managed);
                }
                assert_eq!(
                    crate::npc::begin_scout_activation(&rules, &mut managed, Some(&domains)),
                    events
                );
                crate::npc::finish_scout_activation(&rules, &mut managed);
                assert_eq!(serde_json::to_value(&managed).unwrap(), expected);
            }

            let player = standalone.players.get(barbarian).unwrap();
            assert!(player.technologies.contains("sailing"));
            assert!(player.technologies.contains("bronze_working"));
            assert!(!player.technologies.contains("shipbuilding"));
            assert_eq!(
                player.technologies.contains(authored_technology),
                alive_majors == 2
            );
            assert_eq!(player.civics.contains("code_of_laws"), alive_majors == 2);
            for kind in ResearchKind::ALL {
                assert_eq!(kind.repeatable_completions(player), 1);
                assert_eq!(kind.track(player).invested(kind.repeatable_key()), 100);
                assert!(!kind.completed(player, "undefined_progress"));
                assert_eq!(kind.track(player).invested("undefined_progress"), 200);
            }
        }
    }

    #[test]
    fn shared_repeatable_membership_retains_work_and_closes_completed_destination() {
        let (rules, mut game, barbarian) = fixture(32, 1, false);
        for kind in ResearchKind::ALL {
            let key = kind.repeatable_key();
            let prerequisites = crate::research::layout::resolve(&rules, &game, kind, key)
                .unwrap()
                .prerequisites
                .to_vec();
            for (_, major) in game
                .players
                .iter_mut()
                .filter(|(_, p)| p.kind == PlayerKind::Major)
            {
                kind.insert_completion(major, key);
            }
            let player = game.players.get_mut(barbarian).unwrap();
            if !kind.is_civic() {
                // The repeatable completion has no unowned successor in this fixture.
                for technology in rules
                    .technologies
                    .keys()
                    .filter(|&technology| technology != key)
                {
                    kind.insert_completion(player, technology);
                }
            }
            for prerequisite in prerequisites {
                kind.insert_completion(player, &prerequisite);
            }
            let track = kind.track_mut(player);
            track.selected = Some(key.into());
            track.destination = kind.is_civic().then(|| key.into());
            track.investments.insert(key.into(), 100);
            track.overflow = 35.into();
        }
        crate::research::validate_player(&rules, &game, game.players.get(barbarian).unwrap())
            .unwrap();

        let rng = game.rng.clone();
        for _ in 0..2 {
            synchronize_research(&rules, &mut game, barbarian, None);
            assert_eq!(game.rng, rng);
            let player = game.players.get(barbarian).unwrap();
            for kind in ResearchKind::ALL {
                let key = kind.repeatable_key();
                let track = kind.track(player);
                assert_eq!(kind.repeatable_completions(player), 1);
                assert_eq!(track.selected.as_deref(), (!kind.is_civic()).then_some(key));
                assert_eq!(track.destination, None);
                assert_eq!(track.invested(key), 100);
                assert_eq!(track.overflow, 35);
            }
            crate::research::validate_player(&rules, &game, player).unwrap();
        }
    }

    #[test]
    fn initial_scout_searches_three_rings_in_stock_order() {
        use crate::ids::DistrictId;
        let (rules, mut game, barbarian) = fixture(11, 11, false);
        let home = PlotId(60);
        let def = &rules.units["scout"];
        let role = Role::Scout { report: None };
        let center = game.board.hex(home).unwrap();
        let by_offset = |game: &Game, q, r| {
            game.board
                .id_at(Hex {
                    q: center.q + q,
                    r: center.r + r,
                })
                .unwrap()
        };
        let first = by_offset(&game, 0, 1);
        let next = by_offset(&game, -1, 0);
        let third_ring_corner = by_offset(&game, 0, 3);
        let third_ring_edge = by_offset(&game, -1, 3);
        game.board.get_mut(home).unwrap().terrain = Terrain::Mountain;
        game.board.get_mut(first).unwrap().owner = Some(PlayerId(0));
        assert_eq!(
            initial_unit_site(&rules, &game, home, barbarian, role, def),
            Some(first)
        );
        game.board.get_mut(first).unwrap().district = Some(DistrictId(0));
        assert_eq!(
            initial_unit_site(&rules, &game, home, barbarian, role, def),
            Some(next)
        );

        let inner: Vec<_> = initial_sites(&game, home, 2).collect();
        for id in inner {
            game.board.get_mut(id).unwrap().terrain = Terrain::Mountain;
        }
        game.board.get_mut(third_ring_corner).unwrap().terrain = Terrain::Mountain;
        assert_eq!(
            initial_unit_site(&rules, &game, home, barbarian, role, def),
            Some(third_ring_edge)
        );
        assert_eq!(
            initial_unit_site(&rules, &game, home, barbarian, Role::Guardian, def),
            None
        );
    }

    #[test]
    fn a_rejected_galley_site_tries_revealed_alternates_before_the_next_ring_entry() {
        let (rules, mut game, barbarian) = fixture(11, 11, false);
        let home = PlotId(60);
        let role = Role::Scout { report: None };
        let def = &rules.units["galley"];
        let center = game.board.hex(home).unwrap();
        let site = |q, r| {
            game.board
                .id_at(Hex {
                    q: center.q + q,
                    r: center.r + r,
                })
                .unwrap()
        };
        let (ocean, near, far, next) = (site(0, 1), site(0, 2), site(0, 3), site(-1, 0));
        game.board.get_mut(ocean).unwrap().terrain = Terrain::Ocean;
        for id in [near, far, next] {
            game.board.get_mut(id).unwrap().terrain = Terrain::Coast;
        }
        game.players
            .get_mut(barbarian)
            .unwrap()
            .discovered
            .insert(far);
        let occupant = game.units.insert(Unit {
            owner: barbarian,
            kind: "builder".into(),
            plot: far,
            hp: 100,
            embarked: true,
            ..Unit::default()
        });
        assert_eq!(
            initial_unit_site(&rules, &game, home, barbarian, role, def),
            Some(far),
        );
        game.units.get_mut(occupant).unwrap().owner = PlayerId(0);
        assert_eq!(
            initial_unit_site(&rules, &game, home, barbarian, role, def),
            Some(next),
        );
        crate::engine::create_unit(&rules, &mut game, barbarian, "spearman", home);
        assert_eq!(
            initial_unit_site(&rules, &game, home, barbarian, role, def),
            Some(near),
        );
    }
}
