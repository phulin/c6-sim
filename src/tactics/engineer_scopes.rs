use super::*;

/// Per-plot work uses charted terrain and the local worker placement grant.
pub(super) fn site_work<'a>(
    stock: bool,
    player: &Player,
    unit: &Unit,
    tile: &Plot,
    adjacent: &[PlotId],
    known_tile: impl Fn(PlotId) -> Option<&'a Plot>,
    airstrip_site_granted: impl FnOnce() -> bool,
) -> Vec<EngineerWork> {
    let mut work = Vec::new();
    let land = !matches!(
        tile.terrain,
        Terrain::Coast | Terrain::Ocean | Terrain::Mountain
    );
    if land && tile.owner.is_none_or(|p| p == unit.owner) {
        if !stock {
            if unit.charges > 0 && !tile.road.exists() {
                work.push(EngineerWork::Road);
            }
            if tile.road != crate::RouteTier::Railroad
                && player.technologies.contains("steam_power")
                && player.available_resource("iron") > 0
                && player.available_resource("coal") > 0
            {
                work.push(EngineerWork::Railroad);
            }
        }
        if unit.charges > 0
            && tile.city.is_none()
            && tile.district.is_none()
            && tile.improvement.is_none()
        {
            if tile.feature.is_none() && player.technologies.contains("siege_tactics") {
                work.push(EngineerWork::Fort);
            }
            if tile.owner == Some(unit.owner)
                && !tile.hills
                && player.technologies.contains("rocketry")
            {
                work.push(EngineerWork::MissileSilo);
            }
        }
    }
    if unit.charges > 0 {
        if unit.hp > 0
            && player.technologies.contains("flight")
            && engineers::airstrip_site(tile, unit.owner)
            && airstrip_site_granted()
        {
            work.push(EngineerWork::Airstrip);
        }
        if player.technologies.contains("chemistry") {
            work.extend(
                adjacent
                    .iter()
                    .copied()
                    .filter(|&plot| {
                        known_tile(plot).is_some_and(|tile| {
                            tile.terrain == Terrain::Mountain
                                && tile.owner == Some(unit.owner)
                                && tile.improvement.is_none()
                        })
                    })
                    .map(|plot| EngineerWork::MountainTunnel { plot }),
            );
        }
    }
    work
}

pub(super) fn contribution_already_funded<'a>(
    city_id: CityId,
    city: &City,
    production: &Production,
    speed_percent: u32,
    disclosed_district: impl FnOnce(PlotId) -> Option<&'a District>,
) -> bool {
    let Production::District { kind, plot, .. } = production else {
        return false;
    };
    // A visible placement and the owner's record can establish the locked cost.
    // Other prices can depend on facts outside the player's view.
    let Some(district) = disclosed_district(*plot).filter(|district| {
        district.city == city_id
            && district.kind == *kind
            && district.plot == *plot
            && !crate::production::district_completed(district)
    }) else {
        return false;
    };
    let cost = if district.construction_cost_is_fixed {
        district.construction_cost
    } else {
        crate::query::scale_production_cost(district.construction_cost, speed_percent)
    };
    cost <= city.production_bank.invested(production)
}
