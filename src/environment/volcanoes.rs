use super::*;
use crate::{
    geography::{NaturalWonder, VolcanoProfile, WonderInstance},
    rng::Rng,
};

const ACTIVATION_SALT: u64 = 0x51ba_239c_8de7_a140;
const DURATION_SALT: u64 = 0x8ef4_0d28_76a5_cb13;
const ERUPTION_SALT: u64 = 0x425d_b7f9_3c06_ea81;
const SEVERITY_SALT: u64 = 0xbb28_df16_56c9_1972;
const OUTER_RING_SALT: u64 = 0xfda8_8920_127e_6aa7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VolcanoActivity {
    Dormant,
    Active,
    Erupting,
}

impl DisasterKind {
    /// The player-facing eruption name at the given simulator severity.
    pub fn eruption_name(self, severity: u32) -> Option<&'static str> {
        if self != Self::Volcano {
            return None;
        }
        match severity {
            1 => Some("Gentle Eruption"),
            2 => Some("Catastrophic Eruption"),
            3 => Some("Megacolossal Eruption"),
            _ => None,
        }
    }
}

fn volcanic_wonder(game: &Game, plot: PlotId) -> Option<&WonderInstance> {
    let (id, kind) = geography::natural_wonder_at(game, plot)?;
    VolcanoProfile::for_wonder(kind)?;
    game.systems.geography.wonders.get(&id)
}

pub(super) fn ordinary_volcano(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .hazards
        .get(&plot)
        .is_some_and(|h| h.volcano && !h.submerged)
        && game
            .board
            .get(plot)
            .is_some_and(|tile| tile.terrain == Terrain::Mountain)
        && geography::natural_wonder_at(game, plot).is_none()
}

fn ordinary_volcano_active(game: &Game, plot: PlotId) -> bool {
    game.systems
        .environment
        .volcano_active_until
        .get(&plot)
        .is_some_and(|&until| game.turn < until)
}

fn current_eruptions(game: &Game) -> impl Iterator<Item = PlotId> + '_ {
    game.systems
        .environment
        .events
        .iter()
        .rev()
        .take_while(|event| match event {
            Event::Disaster { turn, .. }
            | Event::SeaRise { turn, .. }
            | Event::EraChanged { turn, .. } => *turn >= game.turn,
            Event::HistoricMoment { .. } | Event::EraScore { .. } => true,
        })
        .filter_map(|event| match *event {
            Event::Disaster {
                turn,
                kind: DisasterKind::Volcano,
                epicenter,
                ..
            } if turn == game.turn => Some(epicenter),
            _ => None,
        })
}

/// Current status of a volcanic site, including eruptions resolved this turn.
pub fn volcano_activity(game: &Game, plot: PlotId) -> Option<VolcanoActivity> {
    activity_with_eruptions(game, plot, |source| {
        current_eruptions(game).any(|epicenter| epicenter == source)
    })
}

fn activity_with_eruptions(
    game: &Game,
    plot: PlotId,
    erupting: impl Fn(PlotId) -> bool,
) -> Option<VolcanoActivity> {
    if let Some(wonder) = volcanic_wonder(game, plot) {
        return Some(if wonder.tiles.iter().copied().any(erupting) {
            VolcanoActivity::Erupting
        } else {
            VolcanoActivity::Active
        });
    }
    ordinary_volcano(game, plot).then(|| {
        if erupting(plot) {
            VolcanoActivity::Erupting
        } else if ordinary_volcano_active(game, plot) {
            VolcanoActivity::Active
        } else {
            VolcanoActivity::Dormant
        }
    })
}

pub(super) fn visible_activity(
    game: &Game,
    visible: &BTreeSet<PlotId>,
    known_hazards: &BTreeMap<PlotId, HazardMetadata>,
) -> BTreeMap<PlotId, VolcanoActivity> {
    let mut sites: BTreeSet<_> = known_hazards
        .iter()
        .filter_map(|(&plot, hazard)| hazard.volcano.then_some(plot))
        .collect();
    sites.extend(
        game.systems
            .geography
            .wonders
            .values()
            .filter(|wonder| VolcanoProfile::for_wonder(wonder.kind).is_some())
            .flat_map(|wonder| wonder.tiles.intersection(visible))
            .copied(),
    );
    if sites.is_empty() {
        return BTreeMap::new();
    }
    let erupting: BTreeSet<_> = current_eruptions(game).collect();
    sites
        .into_iter()
        .filter_map(|plot| {
            activity_with_eruptions(game, plot, |source| erupting.contains(&source))
                .map(|activity| (plot, activity))
        })
        .collect()
}

pub(super) fn natural_eruption_eligible(game: &Game, plot: PlotId) -> bool {
    if let Some(wonder) = volcanic_wonder(game, plot) {
        return wonder.tiles.first() == Some(&plot)
            && !current_eruptions(game).any(|source| wonder.tiles.contains(&source));
    }
    ordinary_volcano_active(game, plot)
        && ordinary_volcano(game, plot)
        && !current_eruptions(game).any(|source| source == plot)
}

fn roll(seed: u64, turn: u32, plot: PlotId, salt: u64) -> u64 {
    let time_and_place = (u64::from(turn) << 32) | u64::from(plot.0);
    mix_u64(seed ^ time_and_place ^ salt)
}

pub(super) fn advance_volcanoes(rules: &Ruleset, game: &mut Game) {
    let ordinary_sites: Vec<_> = game
        .systems
        .environment
        .hazards
        .iter()
        .filter_map(|(&plot, hazard)| {
            (hazard.volcano && ordinary_volcano(game, plot)).then_some(plot)
        })
        .collect();
    let erupting: BTreeSet<_> = current_eruptions(game).collect();
    let intensity = game.systems.environment.disaster_intensity;
    let level = u32::from(u8::from(intensity));
    let speed = speed_percent(game);
    // At Standard speed, the thresholds are chances per thousand.
    let roll_scale = 10 * u64::from(speed);
    let seed = game.seed;
    let turn = game.turn;
    let activity = &mut game.systems.environment.volcano_active_until;
    activity.retain(|plot, _| ordinary_sites.binary_search(plot).is_ok());

    let mut eligible = BTreeMap::new();
    for plot in ordinary_sites {
        match activity.get(&plot) {
            Some(&until) if until <= turn => {
                activity.remove(&plot);
            }
            Some(_) if !erupting.contains(&plot) => {
                eligible.insert(plot, None);
            }
            // A newly active site will have been visible for a round before its first roll.
            None if !erupting.contains(&plot)
                && roll(seed, turn, plot, ACTIVATION_SALT) % roll_scale
                    < u64::from(10 * (level + 1)) =>
            {
                let jitter = (roll(seed, turn, plot, DURATION_SALT) % 13) as u32;
                let duration = ((12 + 6 * level + jitter) * speed / 100).max(1);
                activity.insert(plot, turn.saturating_add(duration));
            }
            _ => (),
        }
    }

    for wonder in game.systems.geography.wonders.values() {
        if let Some(profile) = VolcanoProfile::for_wonder(wonder.kind)
            && let Some(&plot) = wonder.tiles.first()
            && wonder.tiles.is_disjoint(&erupting)
        {
            eligible.insert(plot, Some(profile));
        }
    }

    for (plot, profile) in eligible {
        let chance = intensity.base_chance() * profile.map_or(1, |profile| profile.eruption_weight);
        if roll(seed, turn, plot, ERUPTION_SALT) % roll_scale < u64::from(chance) {
            let mut local_rng = Rng::new(roll(seed, turn, plot, SEVERITY_SALT));
            let severity = intensity.roll_severity(&mut local_rng);
            let severity = profile.map_or(severity, |profile| {
                severity.clamp(profile.minimum_severity, profile.maximum_severity)
            });
            resolve_disaster(rules, game, DisasterKind::Volcano, plot, severity);
        }
    }
}

pub(super) fn volcanic_footprint(game: &Game, epicenter: PlotId, severity: u32) -> Vec<PlotId> {
    if game.board.get(epicenter).is_none() {
        return Vec::new();
    }
    let wonder = volcanic_wonder(game, epicenter);
    let source = wonder.map_or_else(
        || BTreeSet::from([epicenter]),
        |wonder| wonder.tiles.clone(),
    );
    let mut affected: BTreeSet<_> = source
        .iter()
        .flat_map(|&plot| game.board.neighbors(plot))
        .filter(|plot| !source.contains(plot))
        .collect();
    if wonder.is_none() && !ordinary_volcano(game, epicenter) {
        // Scripted impacts at arbitrary coordinates retain their center and adjacent tiles.
        affected.insert(epicenter);
        return affected.into_iter().collect();
    }

    let kind = wonder.map(|wonder| wonder.kind);
    let intensity = game.systems.environment.disaster_intensity;
    let heavy = matches!(
        intensity,
        DisasterIntensity::Heavy | DisasterIntensity::Hyperreal
    );
    let wide = kind == Some(NaturalWonder::MountVesuvius) && severity == 3
        || heavy
            && (severity == 3 || kind == Some(NaturalWonder::MountKilimanjaro) && severity == 2);
    if wide {
        let anchor = source.first().unwrap();
        let salt = OUTER_RING_SALT ^ u64::from(anchor.0).rotate_left(17);
        let outer: BTreeSet<_> = affected
            .iter()
            .flat_map(|&plot| game.board.neighbors(plot))
            .filter(|plot| !source.contains(plot) && !affected.contains(plot))
            .filter(|&plot| roll(game.seed, game.turn, plot, salt).is_multiple_of(3))
            .collect();
        affected.extend(outer);
    }
    affected.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::Board,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn mountainless_island_gains_an_inland_volcano_and_tiny_island_stays_passable() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.units = Default::default();
        game.systems.geography = Default::default();
        game.board = Board::new(
            11,
            7,
            false,
            Plot {
                terrain: Terrain::Ocean,
                ..Plot::default()
            },
        );
        let inland = PlotId(36);
        let tiny_island = PlotId(42);
        let ring = game.board.neighbors(inland);
        assert_eq!(ring.len(), 6);
        for plot in ring.iter().copied().chain([inland, tiny_island]) {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        let reserved = BTreeSet::new();
        geography::initialize_preserving(&rules, &mut game, &reserved, Some(&BTreeSet::new()));
        assert_ne!(
            geography::continent(&game, inland),
            geography::continent(&game, tiny_island)
        );

        prepare_volcano_mountains(&mut game, &reserved);
        init_game(&mut game);

        assert!(ordinary_volcano(&game, inland));
        assert!(ring.into_iter().all(|plot| {
            query::is_passable_land(game.board.get(plot).unwrap())
                && !game.board.has_cliff(inland, plot)
        }));
        assert!(query::is_passable_land(
            game.board.get(tiny_island).unwrap()
        ));
        assert!(!game.systems.environment.hazards[&tiny_island].volcano);
    }
}
