//! Gathering Storm pillage rewards. No random selection or hidden policy decisions.
use super::*;
use crate::yields::Yields;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plunder {
    Gold(i32),
    Faith(i32),
    Science(i32),
    Culture(i32),
    Healing(i32),
    None,
}
/// Base amounts at Standard speed, before research progress and Raid/Total War.
/// Unique replacements inherit their family's entry at the caller boundary.
pub fn plunder(kind: &str, district: bool) -> Option<Plunder> {
    use Plunder::*;
    Some(if district {
        match kind {
            "campus" | "industrial_zone" | "spaceport" => Science(25),
            "theater_square" => Culture(25),
            "holy_site" | "preserve" => Faith(25),
            "commercial_hub" | "harbor" | "aerodrome" | "canal" | "neighborhood"
            | "government_plaza" | "diplomatic_quarter" => Gold(50),
            "aqueduct" | "entertainment_complex" | "water_park" | "dam" => Healing(50),
            "encampment" | "city_center" => return Option::None,
            _ => return Option::None,
        }
    } else {
        match kind {
            "route" => None,
            "farm" | "fishing_boats" | "fishery" | "fort" | "roman_fort" | "pa"
            | "terrace_farm" | "polder" | "kampung" | "stepwell" | "outback_station"
            | "mekewap" | "cahokia_mounds" | "hacienda" => Healing(50),
            "quarry" | "plantation" | "alcazar" | "colossal_head" | "kurgan" | "mission"
            | "monastery" | "mahavihara" | "moai" | "nazca_line" | "nubian_pyramid"
            | "rock_hewn_church" | "sphinx" | "ziggurat" => Faith(25),
            "great_wall" => Gold(100),
            "mine" | "lumber_mill" | "pasture" | "camp" | "oil_well" | "offshore_oil_rig"
            | "solar_farm" | "wind_farm" | "offshore_wind_farm" | "geothermal_plant"
            | "seaside_resort" | "ski_resort" | "airstrip" | "missile_silo" | "mountain_tunnel"
            | "qhapaq_nan" | "chateau" | "golf_course" | "ice_hockey_rink" | "open_air_museum"
            | "pairidaeza" | "batey" | "chemamull" | "seastead" | "feitoria" | "industry"
            | "corporation" | "city_park" => Gold(50),
            _ => return Option::None,
        }
    })
}
/// Scale by the greater proportion of known technology/civics (up to +900%),
/// then game speed and the equipped pillage policy. Returned in hundredths.
pub fn scaled_pillage_amount(rules: &Ruleset, game: &Game, actor: PlayerId, base: i32) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    let tech_total = rules.technologies.len().max(1) as i64;
    let civic_total = rules.civics.len().max(1) as i64;
    let tech = p
        .technologies
        .iter()
        .filter(|k| rules.technologies.contains_key(*k))
        .count() as i64;
    let civic = p
        .civics
        .iter()
        .filter(|k| rules.civics.contains_key(*k))
        .count() as i64;
    let (known, total) = if tech * civic_total >= civic * tech_total {
        (tech, tech_total)
    } else {
        (civic, civic_total)
    };
    let multiplier = 100 + 900 * known.min(total) / total;
    let policy = 100
        + crate::ordinary_content::active_policy_effects(game, actor)
            .filter_map(|e| {
                if let crate::ordinary_content::PolicyEffect::PillageYieldPercent {
                    percent, ..
                } = e
                {
                    Some(percent)
                } else {
                    None
                }
            })
            .sum::<i32>();
    (i64::from(base)
        * multiplier
        * i64::from(crate::environment::speed_percent(game))
        * i64::from(policy)
        / 10000)
        .clamp(0, i64::from(i32::MAX)) as i32
}
pub fn pillage_reward(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: &str,
    district: bool,
) -> Option<(Yields, i32)> {
    let mut yields = Yields::ZERO;
    let mut healing = 0;
    match plunder(kind, district)? {
        Plunder::Gold(n) => yields.gold = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Faith(n) => yields.faith = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Science(n) => yields.science = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Culture(n) => yields.culture = scaled_pillage_amount(rules, game, actor, n),
        Plunder::Healing(n) => healing = n,
        Plunder::None => {}
    }
    if kind != "route" {
        let faith = crate::ordinary_content::chapel_pillage_faith(rules, game, actor, district);
        yields.faith += scaled_pillage_amount(rules, game, actor, faith) / 100;
    }
    Some((yields, healing))
}
