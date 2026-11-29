use super::{CampKind, Game, PlayerId, PlayerKind, PlotId, Role, camps::nearby_horses};
use crate::model::UnitKind;
use crate::{
    hex::Hex,
    model::Plot,
    query::{is_navigable_water, is_passable_land, is_water},
    research::{ResearchKey, ResearchKind, membership::TechnologyId},
    rules::{Domain, Ruleset, UnitAcquisition, UnitClass, UnitDef},
    standard_rules::definition_order::{CIVICS, TECHNOLOGIES},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt};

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

pub(super) fn synchronize_research(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    const FREE_TECHNOLOGIES: [ResearchKey; 3] = [
        ResearchKey::Technology(TechnologyId::Sailing),
        ResearchKey::Technology(TechnologyId::BronzeWorking),
        ResearchKey::Technology(TechnologyId::Shipbuilding),
    ];
    let majors: Vec<_> = game
        .players
        .iter()
        .filter_map(|(_, player)| {
            (player.alive && player.kind == PlayerKind::Major).then_some(player)
        })
        .collect();
    let threshold = majors.len().div_ceil(2).max(1);
    let barbarian = game.players.get(owner).expect("living Barbarian player");
    let discovered = ResearchKind::ALL.map(|kind| {
        let order = if kind.is_civic() {
            CIVICS
        } else {
            TECHNOLOGIES
        };
        order
            .iter()
            .copied()
            .filter(|key| {
                kind.definitions(rules).contains_key(key)
                    && !kind.completed(barbarian, key)
                    && (FREE_TECHNOLOGIES.contains(key)
                        || majors
                            .iter()
                            .filter(|major| kind.completed(major, key))
                            .take(threshold)
                            .count()
                            == threshold)
            })
            .collect::<Vec<_>>()
    });
    // Determine eligibility before granting any of the items. Publish each
    // track in definition order so successive Technologies see earlier grants.
    for (kind, keys) in ResearchKind::ALL.into_iter().zip(discovered) {
        for key in keys {
            grant_research(rules, game, owner, kind, &key);
        }
    }
}

fn grant_research(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    kind: ResearchKind,
    key: &ResearchKey,
) {
    let changed = kind.insert_game_completion(game, owner, key).unwrap();
    let barbarian = game.players.get_mut(owner).unwrap();
    // The first repeatable membership leaves existing work playable.
    if key != kind.repeatable_key() {
        kind.track_mut(barbarian).clear_completed(key);
    }
    if kind.is_civic() {
        let track = kind.track_mut(barbarian);
        if track.selected.as_ref() == Some(key) {
            track.selected = None;
        }
        // Barbarian Civic completion leaves no automatic successor. A legacy route has to
        // be replanned after a grant, so retain only its still-active selection.
        if track.selected.is_none()
            || track.queue.is_none()
            || track.destination.as_ref() == Some(key)
        {
            track.destination = None;
            track.queue = None;
        }
    } else {
        select_next_technology(rules, game, owner);
    }
    if changed {
        crate::research_boosts::research_completed(game, owner, *key);
    }
}

pub(super) fn queue_missing_technology(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    if game.players.get(owner).unwrap().research.selected.is_none() {
        select_next_technology(rules, game, owner);
    }
}

fn select_next_technology(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    let kind = ResearchKind::Technology;
    let barbarian = game.players.get(owner).unwrap();
    let candidates: Vec<_> = TECHNOLOGIES
        .iter()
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
) -> Option<(UnitKind, &'a UnitDef)> {
    use UnitClass::*;
    let (class, keys): (_, &[_]) = match role {
        Role::Guardian => (
            AntiCavalry,
            &[
                UnitKind::Spearman,
                UnitKind::Pikeman,
                UnitKind::PikeAndShot,
                UnitKind::AntiTankCrew,
                UnitKind::ModernAt,
            ],
        ),
        Role::Scout { .. } if kind == CampKind::Naval => (
            NavalMelee,
            &[
                UnitKind::Galley,
                UnitKind::Caravel,
                UnitKind::Ironclad,
                UnitKind::Destroyer,
            ],
        ),
        Role::Scout { .. } => (
            Recon,
            &[
                UnitKind::Scout,
                UnitKind::Skirmisher,
                UnitKind::Ranger,
                UnitKind::SpecOps,
            ],
        ),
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
                && !rules.unique_content.items.contains_key(*key)
                && def
                    .requirements
                    .technology
                    .as_ref()
                    .is_none_or(|tech| barbarian.technologies.contains(tech))
                && def
                    .requirements
                    .civic
                    .as_ref()
                    .is_none_or(|civic| barbarian.civics.contains(civic))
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
        can_enter_ocean: barbarian.technologies.contains(&TechnologyId::Cartography),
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
        if occupant.plot != target || crate::trade::is_trader(occupant.kind) {
            return false;
        }
        rules.units.get(occupant.kind).is_none_or(|other| {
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
    use super::*;
    use crate::research::membership::CivicId;
    use crate::{
        hex::Board,
        model::{Player, Terrain, Unit},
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
    fn compiled_stock_synchronization_matches_standalone_with_edited_definitions() {
        for alive_majors in [2, 3] {
            let (mut rules, mut game, barbarian) = fixture(32, 1, false);

            let authored_technology = TechnologyId::Cartography;
            rules
                .technologies
                .remove(&TechnologyId::Shipbuilding.into())
                .unwrap();
            rules.technologies.insert(
                authored_technology.into(),
                rules.technologies[&ResearchKey::Technology(TechnologyId::SteamPower)].clone(),
            );

            let uninstalled = |kind| match kind {
                ResearchKind::Technology => &ResearchKey::Technology(TechnologyId::Shipbuilding),
                ResearchKind::Civic => &ResearchKey::Civic(CivicId::MilitaryTradition),
            };
            rules.civics.remove(uninstalled(ResearchKind::Civic));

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
                    major.civics.insert(CivicId::CodeOfLaws);
                }
                for kind in ResearchKind::ALL {
                    kind.insert_completion(major, kind.repeatable_key());
                    kind.insert_completion(major, uninstalled(kind));
                }
                major.technologies.insert(TechnologyId::Shipbuilding);
            }
            let player = game.players.get_mut(barbarian).unwrap();
            for kind in ResearchKind::ALL {
                let investments = &mut kind.track_mut(player).investments;
                investments.insert(*kind.repeatable_key(), 100);
                investments.insert(*uninstalled(kind), 200);
            }

            let mut standalone = game.clone();
            let events = crate::npc::on_round(&rules, &mut standalone);
            assert!(events.is_empty());
            let expected = serde_json::to_value(&standalone).unwrap();
            {
                let mut managed: Game =
                    serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
                assert_eq!(
                    crate::npc::begin_scout_activation(&rules, &mut managed),
                    events
                );
                crate::npc::finish_scout_activation(&rules, &mut managed);
                assert_eq!(serde_json::to_value(&managed).unwrap(), expected);
            }

            let player = standalone.players.get(barbarian).unwrap();
            assert!(player.technologies.contains(&TechnologyId::Sailing));
            assert!(player.technologies.contains(&TechnologyId::BronzeWorking));
            assert!(!player.technologies.contains(&TechnologyId::Shipbuilding));
            assert_eq!(
                player.technologies.contains(&authored_technology),
                alive_majors == 2
            );
            assert_eq!(
                player.civics.contains(&CivicId::CodeOfLaws),
                alive_majors == 2
            );
            for kind in ResearchKind::ALL {
                assert_eq!(kind.repeatable_completions(player), 1);
                assert_eq!(kind.track(player).invested(kind.repeatable_key()), 100);
                assert!(!kind.completed(player, uninstalled(kind)));
                assert_eq!(kind.track(player).invested(uninstalled(kind)), 200);
            }
        }
    }

    #[test]
    fn a_rejected_galley_site_tries_revealed_alternates_before_the_next_ring_entry() {
        let (rules, mut game, barbarian) = fixture(11, 11, false);
        let home = PlotId(60);
        let role = Role::Scout { report: None };
        let def = &rules.units[UnitKind::Galley];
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
            kind: UnitKind::Builder,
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
        crate::engine::create_unit(&rules, &mut game, barbarian, UnitKind::Spearman, home);
        assert_eq!(
            initial_unit_site(&rules, &game, home, barbarian, role, def),
            Some(near),
        );
    }
}
