use crate::model::ResourceKind;
use crate::research::membership::TechnologyId;
use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::{Game, PlayerKind},
    query,
    rules::{ResourceClass, Ruleset},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type CityLuxuryAwards = BTreeMap<CityId, BTreeMap<ResourceKind, i32>>;

/// The departing city competes for allocation triggered by its resource debits.
pub(crate) struct CityLuxuryLoss {
    pub(crate) owner: PlayerId,
    pub(crate) city: CityId,
    pub(crate) roster: Vec<CityId>,
    pub(crate) rank: i64,
}

/// The Luxury Resources currently assigned to cities by each owner.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LuxuryAmenitiesState {
    by_owner: BTreeMap<PlayerId, CityLuxuryAwards>,
    #[serde(default)]
    connected_plots: BTreeMap<PlotId, (PlayerId, ResourceKind)>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    changed_plots: BTreeSet<PlotId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    changed_owners: BTreeSet<PlayerId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    changed_city_states: BTreeSet<PlayerId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    city_state_access: BTreeMap<PlayerId, CityStateAccess>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct CityStateAccess {
    imports: BTreeMap<PlayerId, u8>,
    special: BTreeSet<PlayerId>,
}

impl CityStateAccess {
    fn new(game: &Game, city_state: PlayerId) -> Self {
        let (imports, suzerain) = crate::diplomacy::city_state_luxury_access(game, city_state);
        Self {
            imports,
            special: crate::diplomacy::special_luxury_access_owners(game, city_state, suzerain),
        }
    }

    fn is_empty(&self) -> bool {
        self.imports.is_empty() && self.special.is_empty()
    }
}

pub(crate) fn initialize_luxury_amenities(rules: &Ruleset, game: &mut Game) {
    {
        let mut state = initial_state(rules, game);
        state
            .changed_owners
            .extend(state.connected_plots.values().map(|(owner, _)| *owner));
        game.systems.luxury_amenities = Some(state);
        reconcile_luxury_amenities(rules, game);
    }
}

pub(crate) fn settle_luxury_amenities(rules: &Ruleset, game: &mut Game, owner: PlayerId) -> bool {
    // Saves made before awards were stored have no prior allocation to restore.
    // Derive a starting allocation for each owner before persisting future updates.
    if game.systems.luxury_amenities.is_none() {
        let by_owner: BTreeMap<_, _> = game
            .players
            .iter()
            .filter(|(_, player)| player.alive)
            .filter_map(|(id, _)| {
                let awards = query::allocate_stock_luxuries(rules, game, id, None);
                (!awards.is_empty()).then_some((id, awards))
            })
            .collect();
        game.systems.luxury_amenities = Some(LuxuryAmenitiesState {
            by_owner,
            ..initial_state(rules, game)
        });
        return true;
    }
    let awards = query::allocate_stock_luxuries(rules, game, owner, None);
    store_luxury_awards(game, owner, awards)
}

fn store_luxury_awards(game: &mut Game, owner: PlayerId, awards: CityLuxuryAwards) -> bool {
    let state = game.systems.luxury_amenities.as_mut().unwrap();
    if awards.is_empty() {
        state.by_owner.remove(&owner).is_some()
    } else if state.by_owner.get(&owner) == Some(&awards) {
        false
    } else {
        state.by_owner.insert(owner, awards);
        true
    }
}

fn initial_state(rules: &Ruleset, game: &Game) -> LuxuryAmenitiesState {
    LuxuryAmenitiesState {
        connected_plots: game
            .board
            .ids()
            .filter_map(|plot| Some((plot, connected_resource(rules, game, plot)?)))
            .collect(),
        city_state_access: game
            .systems
            .diplomacy
            .city_states
            .keys()
            .filter_map(|&city_state| {
                let access = CityStateAccess::new(game, city_state);
                (!access.is_empty()).then_some((city_state, access))
            })
            .collect(),
        ..LuxuryAmenitiesState::default()
    }
}

fn connected_resource(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
) -> Option<(PlayerId, ResourceKind)> {
    let owner = game.board.get(plot)?.owner?;
    let key = super::connected_deposit(rules, game, plot)?;
    (rules.resources[key].class != ResourceClass::Strategic
        && super::resource_revealed(rules, game, owner, key))
    .then(|| (owner, key))
}

pub(crate) fn note_luxury_plot_change(game: &mut Game, plot: PlotId) {
    if let Some(state) = game.systems.luxury_amenities.as_mut()
        && (game
            .board
            .get(plot)
            .is_some_and(|tile| tile.resource.is_some())
            || state.connected_plots.contains_key(&plot))
    {
        state.changed_plots.insert(plot);
    }
}

pub(crate) fn note_luxury_revelation(rules: &Ruleset, game: &mut Game, technology: TechnologyId) {
    let Some(state) = game.systems.luxury_amenities.as_mut() else {
        return;
    };
    let revealed = |key: ResourceKind| {
        rules.resources.get(key).is_some_and(|resource| {
            resource.class != ResourceClass::Strategic
                && resource.reveal_technology == Some(technology)
        })
    };
    if !rules.resources.keys().any(|key| revealed(key)) {
        return;
    }
    state.changed_plots.extend(game.board.ids().filter(|&plot| {
        game.board
            .get(plot)
            .is_some_and(|tile| tile.owner.is_some() && tile.resource.is_some_and(revealed))
    }));
}

pub(crate) fn note_resource_owner_change(game: &mut Game, owner: PlayerId) {
    if let Some(state) = game.systems.luxury_amenities.as_mut() {
        state.changed_owners.insert(owner);
    }
}

pub(crate) fn note_city_state_luxury_change(game: &mut Game, city_state: PlayerId) {
    if let Some(state) = game.systems.luxury_amenities.as_mut() {
        state.changed_city_states.insert(city_state);
    }
}

pub(crate) fn note_city_state_luxury_access(game: &mut Game) {
    if let Some(state) = game.systems.luxury_amenities.as_mut() {
        state
            .changed_city_states
            .extend(game.systems.diplomacy.city_states.keys().copied());
    }
}

pub(crate) fn remove_city_luxury_awards(game: &mut Game, owner: PlayerId, city: CityId) {
    if let Some(state) = game.systems.luxury_amenities.as_mut()
        && let Some(cities) = state.by_owner.get_mut(&owner)
    {
        cities.remove(&city);
        if cities.is_empty() {
            state.by_owner.remove(&owner);
        }
    }
}

pub(crate) fn prepare_city_luxury_loss(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> Option<CityLuxuryLoss> {
    let state = game.systems.luxury_amenities.as_ref()?;
    let outgoing = game.cities.get(city)?;
    let owner = outgoing.owner;
    let loses_supply = outgoing.territory.iter().any(|plot| {
        state
            .connected_plots
            .get(plot)
            .is_some_and(|(controller, _)| *controller == owner)
    });
    loses_supply.then(|| CityLuxuryLoss {
        owner,
        city,
        roster: game.players.get(owner).unwrap().cities.clone(),
        rank: query::stock_city_luxury_rank(rules, game, city, outgoing),
    })
}

/// Settle changed connections after the physical plot and ownership facts are complete.
pub(crate) fn reconcile_luxury_amenities(rules: &Ruleset, game: &mut Game) -> bool {
    reconcile_luxuries_after_city_loss(rules, game, None)
}

pub(crate) fn reconcile_luxuries_after_city_loss(
    rules: &Ruleset,
    game: &mut Game,
    city_loss: Option<CityLuxuryLoss>,
) -> bool {
    let Some(state) = game.systems.luxury_amenities.as_mut() else {
        return false;
    };
    if state.changed_owners.is_empty()
        && state.changed_plots.is_empty()
        && state.changed_city_states.is_empty()
    {
        return false;
    }
    let mut owners = std::mem::take(&mut state.changed_owners);
    let plots = std::mem::take(&mut state.changed_plots);
    let city_states = std::mem::take(&mut state.changed_city_states);
    let mut states = BTreeSet::new();
    for plot in plots {
        let current = connected_resource(rules, game, plot);
        let state = game.systems.luxury_amenities.as_mut().unwrap();
        if state.connected_plots.get(&plot) == current.as_ref() {
            continue;
        }
        let previous = match current {
            Some(connection) => state.connected_plots.insert(plot, connection),
            None => state.connected_plots.remove(&plot),
        };
        for (owner, _) in previous.into_iter().chain(current) {
            owners.insert(owner);
            if game
                .players
                .get(owner)
                .is_some_and(|player| player.kind == PlayerKind::CityState)
            {
                states.insert(owner);
            }
        }
    }
    let empty_access = CityStateAccess::default();
    for city_state in city_states {
        let current = CityStateAccess::new(game, city_state);
        if states.remove(&city_state) {
            owners.extend(current.imports.keys().copied());
        }
        let state = game.systems.luxury_amenities.as_ref().unwrap();
        let previous = match state.city_state_access.get(&city_state) {
            Some(previous) if !current.is_empty() && current == *previous => continue,
            Some(previous) => previous,
            None if current.is_empty() => continue,
            None => &empty_access,
        };
        owners.extend(
            previous
                .special
                .symmetric_difference(&current.special)
                .copied(),
        );
        if previous.imports != current.imports
            && (state
                .connected_plots
                .values()
                .any(|(owner, _)| *owner == city_state)
                || !super::domestic_luxuries(rules, game, city_state).is_empty()
                || (current.imports.is_empty()
                    && !previous.imports.is_empty()
                    && game
                        .players
                        .get(city_state)
                        .is_some_and(|player| !player.alive)))
        {
            owners.extend(
                previous
                    .imports
                    .keys()
                    .chain(current.imports.keys())
                    .filter_map(|owner| {
                        (previous.imports.get(owner) != current.imports.get(owner))
                            .then_some(*owner)
                    }),
            );
        }
        let access = &mut game
            .systems
            .luxury_amenities
            .as_mut()
            .unwrap()
            .city_state_access;
        if current.is_empty() {
            access.remove(&city_state);
        } else {
            access.insert(city_state, current);
        }
    }
    for city_state in states {
        let (imports, _) = crate::diplomacy::city_state_luxury_access(game, city_state);
        owners.extend(imports.into_keys());
    }
    owners.into_iter().fold(false, |changed, owner| {
        let loss = city_loss.as_ref().filter(|loss| loss.owner == owner);
        let mut awards = query::allocate_stock_luxuries(rules, game, owner, loss);
        if let Some(loss) = loss {
            awards.remove(&loss.city);
        }
        store_luxury_awards(game, owner, awards) | changed
    })
}

pub(crate) fn settled_luxury_amenities(
    _rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    city: CityId,
) -> Option<i32> {
    let state = game.systems.luxury_amenities.as_ref()?;
    Some(
        state
            .by_owner
            .get(&owner)
            .and_then(|cities| cities.get(&city))
            .map_or(0, |awards| {
                awards.values().copied().fold(0, i32::saturating_add)
            }),
    )
}

pub(crate) fn validate_luxury_amenities(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let Some(state) = &game.systems.luxury_amenities else {
        return Ok(());
    };
    for (&owner, cities) in &state.by_owner {
        if !game.players.get(owner).is_some_and(|player| player.alive)
            || cities.iter().any(|(&city, awards)| {
                !game
                    .cities
                    .get(city)
                    .is_some_and(|city| city.owner == owner)
                    || awards.is_empty()
                    || awards.iter().any(|(key, &amount)| {
                        amount <= 0
                            || rules
                                .resources
                                .get(*key)
                                .is_none_or(|resource| resource.class == ResourceClass::Strategic)
                    })
            })
        {
            return Err("invalid settled Luxury Resource Amenities".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diplomacy::{GovernorKind, Promotion};
    use crate::model::{CivilizationKind, LeaderKind, PlayerCivilization};
    use crate::{
        congress::{Enactment, Resolution, Side, Target},
        hex::Board,
        model::{City, Plot},
        setup::{GameConfig, new_game},
    };

    #[test]
    fn settlement_reads_live_connections_after_raw_edits_and_load() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let owner = game.active_player;
        let plot = PlotId(0);
        game.board = Board::new(12, 12, false, Plot::default());
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            territory: [plot].into(),
            population: 1,
            ..Default::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(city);
        game.board.plots[0] = Plot {
            owner: Some(owner),
            city: Some(city),
            resource: Some(ResourceKind::Silk),
            ..Default::default()
        };
        initialize_luxury_amenities(&rules, &mut game);
        let allocated = |game: &Game| query::luxury_amenities(&rules, game, city);
        assert_eq!(allocated(&game), 1);

        let wire = serde_json::to_vec(&game).unwrap();
        let mut loaded: Game = serde_json::from_slice(&wire).unwrap();
        assert_eq!(serde_json::to_vec(&loaded).unwrap(), wire);
        for current in [&mut game, &mut loaded] {
            current.systems.environment.hazards.insert(
                plot,
                crate::environment::HazardMetadata {
                    flooded: true,
                    ..Default::default()
                },
            );
            assert!(super::super::connected_luxuries(&rules, current, owner).is_empty());
            assert_eq!(allocated(current), 1);
            assert!(settle_luxury_amenities(&rules, current, owner));
            assert_eq!(allocated(current), 0);
            current.systems.environment.hazards.remove(&plot);
            assert!(settle_luxury_amenities(&rules, current, owner));
            assert_eq!(allocated(current), 1);

            current.board.plots[0].resource = None;
            assert!(settle_luxury_amenities(&rules, current, owner));
            assert_eq!(allocated(current), 0);
        }
    }

    #[test]
    fn stock_resource_order_reranks_cities_between_grants_and_waits_for_a_refresh() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        let owner = game.active_player;
        game.board = Board::new(12, 12, false, Plot::default());
        let cities = [2, 2, 1, 0, 2, 2, 0].map(|amenities_bonus| {
            let plot = PlotId(12 + game.cities.len() as u32);
            let id = game.cities.insert(City {
                plot,
                owner,
                founder: owner,
                population: 1,
                amenities_bonus,
                ..Default::default()
            });
            game.players.get_mut(owner).unwrap().cities.push(id);
            id
        });
        let player = game.players.get_mut(owner).unwrap();
        player.resources.extend([
            (ResourceKind::Diamonds, 2),
            (ResourceKind::Amber, 1),
            (ResourceKind::Perfume, 1),
        ]);
        assert!(settle_luxury_amenities(&rules, &mut game, owner));
        let allocation =
            |game: &Game| cities.map(|city| query::luxury_amenities(&rules, game, city));
        assert_eq!(allocation(&game), [1, 1, 3, 3, 1, 2, 3]);
        game.systems.congress.active.push(Enactment {
            resolution: Resolution::LuxuryPolicy,
            side: Side::B,
            target: Target::Resource(ResourceKind::Amber),
            expires: game.turn + 1,
        });
        assert!(!reconcile_luxury_amenities(&rules, &mut game));
        assert_eq!(allocation(&game), [1, 1, 3, 3, 1, 2, 3]);
        assert!(settle_luxury_amenities(&rules, &mut game, owner));
        assert_eq!(allocation(&game), [1, 1, 2, 2, 1, 1, 2]);

        game.systems.congress.active[0].side = Side::A;
        game.systems.congress.active[0].target = Target::Resource(ResourceKind::Diamonds);
        note_resource_owner_change(&mut game, owner);
        assert!(reconcile_luxury_amenities(&rules, &mut game));
        assert_eq!(allocation(&game), [2, 2, 3, 4, 2, 2, 3]);
    }

    #[test]
    fn stock_city_state_imports_stack_and_gifts_for_the_tlatoani_uses_owned_copies() {
        use crate::diplomacy::{CityState, CityStateCategory, CityStateIdentity};
        use crate::model::{Governor, Player};

        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        let owner = game.active_player;
        let city_state = game.players.insert(Player {
            kind: PlayerKind::CityState,
            alive: true,
            ..Default::default()
        });
        game.systems.diplomacy.city_states.insert(
            city_state,
            CityState {
                identity: CityStateIdentity::Brussels,
                category: CityStateCategory::Industrial,
                quests: BTreeMap::new(),
            },
        );
        game.players
            .get_mut(city_state)
            .unwrap()
            .resources
            .insert(ResourceKind::Diamonds, 2);
        let player = game.players.get_mut(owner).unwrap();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Aztec));
        player.leader = Some(LeaderKind::Montezuma);
        player.envoys.insert(city_state, 3);
        player.resources.insert(ResourceKind::Diamonds, 1);

        let cities = [0, 1, 2, 3, 4, 5, 6].map(|plot| {
            let id = game.cities.insert(City {
                plot: PlotId(plot),
                owner,
                founder: owner,
                population: 1,
                ..Default::default()
            });
            game.players.get_mut(owner).unwrap().cities.push(id);
            id
        });
        let allocation =
            |game: &Game| cities.map(|city| query::luxury_amenities(&rules, game, city));
        assert!(settle_luxury_amenities(&rules, &mut game, owner));
        assert_eq!(allocation(&game), [1, 1, 1, 1, 1, 1, 0]);

        game.systems.congress.active.push(Enactment {
            resolution: Resolution::LuxuryPolicy,
            side: Side::A,
            target: Target::Resource(ResourceKind::Diamonds),
            expires: game.turn + 1,
        });
        assert!(settle_luxury_amenities(&rules, &mut game, owner));
        assert_eq!(allocation(&game), [2; 7]);

        game.players
            .get_mut(owner)
            .unwrap()
            .resources
            .remove(ResourceKind::Diamonds);
        assert!(settle_luxury_amenities(&rules, &mut game, owner));
        assert_eq!(allocation(&game), [2, 1, 1, 1, 1, 1, 1]);

        let host = game.cities.insert(City {
            owner: city_state,
            founder: city_state,
            plot: PlotId(20),
            population: 1,
            ..Default::default()
        });
        game.players.get_mut(city_state).unwrap().cities.push(host);
        game.players
            .get_mut(owner)
            .unwrap()
            .governors
            .push(Governor {
                city: Some(host),
                promotions: [Promotion::Affluence].into(),
                ..Governor::new(GovernorKind::Amani)
            });
        note_city_state_luxury_change(&mut game, city_state);
        assert!(reconcile_luxury_amenities(&rules, &mut game));
        assert_eq!(allocation(&game), [3, 3, 2, 2, 2, 2, 2]);

        let settled = serde_json::to_vec(&game).unwrap();
        note_city_state_luxury_change(&mut game, city_state);
        assert!(!reconcile_luxury_amenities(&rules, &mut game));
        assert_eq!(serde_json::to_vec(&game).unwrap(), settled);

        let player = game.players.get_mut(owner).unwrap();
        player.envoys.remove(&city_state);
        player.governors.clear();
        note_city_state_luxury_change(&mut game, city_state);
        assert!(reconcile_luxury_amenities(&rules, &mut game));
        assert_eq!(allocation(&game), [0; 7]);
        assert!(
            !game
                .systems
                .luxury_amenities
                .as_ref()
                .unwrap()
                .city_state_access
                .contains_key(&city_state)
        );
    }

    #[test]
    fn city_state_special_luxuries_follow_the_suzerain_and_qualifying_allies() {
        use crate::diplomacy::{
            Alliance, AllianceKind, CityState, CityStateCategory, CityStateIdentity,
        };
        use crate::model::{Diplomacy, Governor, Player};

        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                city_states: 0,
                major_players: 3,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        let [suzerain, ally, envoy] = game
            .players
            .iter()
            .filter_map(|(id, player)| (player.kind == PlayerKind::Major).then_some(id))
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let city_state = game.players.insert(Player {
            kind: PlayerKind::CityState,
            alive: true,
            ..Default::default()
        });
        game.systems.diplomacy.city_states.insert(
            city_state,
            CityState {
                identity: CityStateIdentity::Zanzibar,
                category: CityStateCategory::Trade,
                quests: BTreeMap::new(),
            },
        );
        let host = game.cities.insert(City {
            owner: city_state,
            founder: city_state,
            ..Default::default()
        });
        let host_player = game.players.get_mut(city_state).unwrap();
        host_player.cities.push(host);
        host_player.resources.insert(ResourceKind::Diamonds, 1);
        game.players
            .get_mut(suzerain)
            .unwrap()
            .envoys
            .insert(city_state, 3);
        for owner in [suzerain, envoy] {
            game.players
                .get_mut(owner)
                .unwrap()
                .governors
                .push(Governor {
                    city: Some(host),
                    promotions: [Promotion::Affluence].into(),
                    ..Governor::new(GovernorKind::Amani)
                });
        }
        let alliance_key = Diplomacy::key(suzerain, ally);
        game.systems.diplomacy.alliances.insert(
            alliance_key,
            Alliance {
                a: ally,
                b: suzerain,
                kind: AllianceKind::Economic,
                experience: 24000,
                until: game.turn + 10,
                boost_elapsed: 0,
            },
        );
        let imports = BTreeMap::from([(suzerain, 2), (envoy, 1)]);
        let assert_access = |game: &Game, imports, special| {
            assert_eq!(
                CityStateAccess::new(game, city_state),
                CityStateAccess { imports, special }
            );
        };
        assert_access(&game, imports.clone(), [suzerain, ally].into());
        for (owner, count) in [(suzerain, 2), (ally, 0), (envoy, 1)] {
            let held = crate::diplomacy::city_state_luxury_imports(&rules, &game, owner);
            assert_eq!(
                held.get(&ResourceKind::Diamonds)
                    .copied()
                    .unwrap_or_default(),
                count
            );
        }
        assert_eq!(
            crate::diplomacy::amenity_resource_keys(&rules, &game, ally),
            [ResourceKind::Cinnamon, ResourceKind::Cloves].into(),
        );
        assert_eq!(
            serde_json::to_value(CityStateAccess::new(&game, city_state)).unwrap(),
            serde_json::json!({
                "imports": { suzerain.0.to_string(): 2, envoy.0.to_string(): 1 },
                "special": [suzerain, ally]
            })
        );

        game.diplomacy.relation_mut(ally, city_state).at_war = true;
        assert_access(&game, imports.clone(), [suzerain].into());
        game.diplomacy.relation_mut(ally, city_state).at_war = false;
        game.diplomacy.relation_mut(suzerain, city_state).at_war = true;
        assert_access(&game, [(envoy, 1)].into(), [ally].into());
        game.diplomacy.relation_mut(suzerain, city_state).at_war = false;

        game.systems.congress.active.push(Enactment {
            resolution: Resolution::Sovereignty,
            side: Side::B,
            target: Target::CityState(CityStateCategory::Trade.into()),
            expires: game.turn + 1,
        });
        assert_access(&game, imports.clone(), BTreeSet::new());
        game.turn += 1;
        game.systems
            .diplomacy
            .alliances
            .get_mut(&alliance_key)
            .unwrap()
            .experience = 23999;
        assert_access(&game, imports.clone(), [suzerain].into());
        game.systems
            .diplomacy
            .alliances
            .get_mut(&alliance_key)
            .unwrap()
            .experience = 24000;
        game.players.get_mut(ally).unwrap().alive = false;
        assert_access(&game, imports, [suzerain].into());

        game.players.get_mut(city_state).unwrap().alive = false;
        assert!(CityStateAccess::new(&game, city_state).is_empty());
    }
}
