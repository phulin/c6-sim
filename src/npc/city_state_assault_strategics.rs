//! Buyer-side Strategic Resource value for a remembered City Assault target.
use crate::model::ResourceKind;
use crate::research::membership::{ResearchMembership, TechnologyId};
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    civilization::{ContentAccess, ContentKind},
    ids::PlayerId,
    model::{Game, Player, PlayerKind, ProjectKind, UnitKind},
    research::{ResearchKey, ResearchKind, layout, planning::Compiled},
    rules::{
        ResourceClass, Ruleset, UnitAcquisition,
        compiled_units::{CompiledUnits, strategic_research_technology},
    },
    unit_economy,
};

const ONE: i64 = 256;
const FORECAST_LAYERS: usize = 3;
type Technologies = ResearchMembership<TechnologyId>;
type ResearchForecast = [[Option<bool>; TechnologyId::ALL.len()]; FORECAST_LAYERS + 1];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StrategicSnapshots(BTreeMap<PlayerId, OwnerSnapshot>);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct OwnerSnapshot {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    accumulation_q8: BTreeMap<ResourceKind, i64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    demand: BTreeMap<ResourceKind, i64>,
    #[serde(default, skip_serializing_if = "Technologies::is_empty")]
    prior_research: Technologies,
    #[serde(default, skip_serializing_if = "Technologies::is_empty")]
    pending_research: Technologies,
}

impl StrategicSnapshots {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn update(&mut self, owner: PlayerId, update: impl FnOnce(&mut OwnerSnapshot)) {
        let snapshot = self.0.entry(owner).or_default();
        update(snapshot);
        if *snapshot == OwnerSnapshot::default() {
            self.0.remove(&owner);
        }
    }

    pub(crate) fn set_accumulation(
        &mut self,
        owner: PlayerId,
        rates_q8: BTreeMap<ResourceKind, i64>,
    ) {
        self.update(owner, |snapshot| snapshot.accumulation_q8 = rates_q8);
    }

    pub(crate) fn set_demand(&mut self, owner: PlayerId, demand: BTreeMap<ResourceKind, i64>) {
        self.update(owner, |snapshot| snapshot.demand = demand);
    }
}

fn city_state<'a>(_rules: &Ruleset, game: &'a Game, owner: PlayerId) -> Option<&'a Player> {
    game.players
        .get(owner)
        .filter(|player| player.alive && player.kind == PlayerKind::CityState)
}

fn in_research_forecast<'a>(
    prerequisites: impl Fn(TechnologyId) -> Option<&'a [ResearchKey]> + Copy,
    player: &Player,
    technology: TechnologyId,
    layers: usize,
    forecast: &mut ResearchForecast,
) -> bool {
    let index = technology.index();
    if let Some(reachable) = forecast[layers][index] {
        return reachable;
    }
    let reachable = player.technologies.contains(&technology)
        || (layers > 0
            && prerequisites(technology).is_some_and(|parents| {
                parents.iter().all(|parent| {
                    parent.technology().is_some_and(|id| {
                        in_research_forecast(prerequisites, player, id, layers - 1, forecast)
                    })
                })
            }));
    forecast[layers][index] = Some(reachable);
    reachable
}

fn forecast_unit_research<'a>(
    player: &Player,
    sources: impl Iterator<Item = (UnitKind, TechnologyId)>,
    prerequisites: impl Fn(TechnologyId) -> Option<&'a [ResearchKey]> + Copy,
    has_unit_identity: impl Fn(UnitKind) -> bool,
) -> Technologies {
    let mut forecast = [[None; TechnologyId::ALL.len()]; FORECAST_LAYERS + 1];
    let mut research = Technologies::new();
    for (kind, technology) in sources {
        if !research.contains(&technology)
            && !player.technologies.contains(&technology)
            && in_research_forecast(
                prerequisites,
                player,
                technology,
                FORECAST_LAYERS,
                &mut forecast,
            )
            && has_unit_identity(kind)
        {
            research.insert(technology);
        }
    }
    research
}

/// Sample the Research analysis after this activation's technology and civic settlement.
/// Military continues to read the previous analysis until owner deactivation.
pub(crate) fn sample_research(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    compiled: Option<(&Compiled, &CompiledUnits<'_>)>,
) {
    let Some(player) = city_state(rules, game, owner) else {
        return;
    };
    let research = if let Some((graph, units)) = compiled {
        forecast_unit_research(
            player,
            units.strategic_research_sources().iter().copied(),
            |technology| graph.technology_prerequisites(technology),
            |kind| units.get(kind).unwrap().available_to(kind, player),
        )
    } else {
        let sources = rules.units.iter().filter_map(|(kind, unit)| {
            strategic_research_technology(unit).map(|technology| (kind, technology))
        });
        let content = ContentAccess::new(rules, player);
        forecast_unit_research(
            player,
            sources,
            |technology| {
                layout::resolve(rules, game, ResearchKind::Technology, &technology.into())
                    .map(|node| node.prerequisites)
            },
            |kind| content.available(ContentKind::Unit, kind),
        )
    };
    game.systems
        .npc
        .city_state_assault_strategics
        .update(owner, |snapshot| snapshot.pending_research = research);
}

pub(crate) fn finish_activation(game: &mut Game, owner: PlayerId) {
    let snapshots = &mut game.systems.npc.city_state_assault_strategics;
    if snapshots.0.contains_key(&owner) {
        snapshots.update(owner, |snapshot| {
            snapshot.prior_research = std::mem::take(&mut snapshot.pending_research);
        });
    }
}

fn unit_requirement(
    rules: &Ruleset,
    player: &Player,
    snapshot: Option<&OwnerSnapshot>,
    resource: ResourceKind,
) -> Option<i64> {
    let content = ContentAccess::new(rules, player);
    rules
        .units
        .iter()
        .filter_map(|(kind, unit)| {
            let cost = unit
                .resource_cost
                .as_ref()
                .filter(|cost| cost.resource == resource)?;
            let available = unit_economy::availability_for_definition(&content, kind, unit);
            if !available.owned_identity
                || available.hard_obsolete
                || available.acquisition != UnitAcquisition::Trainable
            {
                return None;
            }
            let forecast_unlocks_unit = || {
                unit.requirements
                    .civic
                    .as_ref()
                    .is_none_or(|civic| player.civics.contains(civic))
                    && unit.requirements.technology.as_ref().is_some_and(|goal| {
                        !player.technologies.contains(goal)
                            && snapshot.is_some_and(|facts| facts.prior_research.contains(goal))
                    })
            };
            (available.unlocked || forecast_unlocks_unit())
                .then_some(i64::from(cost.acquisition) + 10 * i64::from(cost.upkeep))
        })
        .max()
}

pub(crate) fn strategic_capture_value_q8(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    resource: ResourceKind,
) -> i32 {
    let Some(player) = city_state(rules, game, owner) else {
        return 0;
    };
    if !rules
        .resources
        .get(resource)
        .is_some_and(|definition| definition.class == ResourceClass::Strategic)
    {
        return 0;
    }
    let snapshot = game.systems.npc.city_state_assault_strategics.0.get(&owner);
    let mut requirement = unit_requirement(rules, player, snapshot, resource);
    let available = i64::from(player.available_resource(resource));
    if let Some(snapshot) = snapshot
        && 2 * available < requirement.unwrap_or(0)
    {
        let demand_q8 = snapshot
            .demand
            .get(&resource)
            .copied()
            .unwrap_or(0)
            .saturating_mul(ONE);
        let accumulation_q8 = snapshot
            .accumulation_q8
            .get(&resource)
            .copied()
            .unwrap_or(0);
        if accumulation_q8 < demand_q8 {
            let shortfall = demand_q8.saturating_sub(accumulation_q8) / ONE;
            requirement = Some(requirement.unwrap_or(0).max(shortfall));
        }
    }
    let Some(maximum) = requirement else {
        return 0;
    };

    let quantity = (2 * maximum - available).clamp(0, 1);
    if quantity == 0 {
        return 0;
    }
    let mut rate_q8 = 0;
    if maximum > 0 {
        let era_ordinal = player.era as i64 + 1;
        rate_q8 = 25 * era_ordinal * ONE / maximum;
        if available == 0 {
            rate_q8 *= 2;
        }
    }
    // The two nuclear-device projects have a stock project resource prerequisite.
    if [
        ProjectKind::BuildNuclearDevice,
        ProjectKind::BuildThermonuclearDevice,
    ]
    .into_iter()
    .filter_map(|key| rules.projects.get(key)?.start_resource.as_ref())
    .any(|cost| cost.resource == resource)
    {
        rate_q8 += 50 * ONE;
    }
    if available <= maximum && available + quantity < maximum {
        rate_q8 = rate_q8 * 3 / 2;
    }
    (quantity * rate_q8).min(800 * ONE) as i32
}

#[cfg(test)]
mod tests;
