//! Gathering Storm-inspired turn-limit scoring over authoritative game state.

use crate::{
    civilization::ContentKind,
    ids::PlayerId,
    model::{Game, PlayerKind},
    research::ResearchKind,
    rules::Ruleset,
};

/// Counts used to derive a civilization's score from a full game snapshot.
/// Territory and beliefs are diagnostic counts with no separate score weight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScoreBreakdown {
    pub cities: u64,
    pub population: u64,
    pub territory: u64,
    pub districts: u64,
    pub unique_districts: u64,
    pub buildings: u64,
    pub wonders: u64,
    pub great_people: u64,
    pub founded_religion: bool,
    pub beliefs: u64,
    pub foreign_religious_cities: u64,
    pub technologies: u64,
    pub civics: u64,
    pub era_score: u64,
}

impl ScoreBreakdown {
    pub fn empire_points(&self) -> u64 {
        5 * self.cities
            + self.population
            + 2 * (self.districts + self.unique_districts)
            + self.buildings
    }

    pub fn religion_points(&self) -> u64 {
        10 * u64::from(self.founded_religion) + 2 * self.foreign_religious_cities
    }

    pub fn total(&self) -> u64 {
        self.empire_points()
            + 15 * self.wonders
            + 5 * self.great_people
            + self.religion_points()
            + 2 * self.technologies
            + 3 * self.civics
            + self.era_score
    }

    pub(super) fn ranking_key(&self) -> [u64; 9] {
        [
            self.total(),
            self.civics,
            self.cities,
            self.districts,
            self.population,
            self.great_people,
            self.religion_points(),
            self.technologies,
            self.wonders,
        ]
    }
}

/// A full-state query for surviving major players. Policy observations do not expose it.
pub fn score_breakdown(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<ScoreBreakdown> {
    let player = game.players.get(actor)?;
    if player.kind != PlayerKind::Major || !player.alive {
        return None;
    }

    let religion = player.religion.and_then(|id| {
        game.world
            .religions
            .get(id)
            .filter(|religion| religion.founder == actor)
            .map(|religion| (id, religion))
    });
    let mut score = ScoreBreakdown {
        territory: game
            .board
            .plots
            .iter()
            .filter(|plot| plot.owner == Some(actor))
            .count() as u64,
        wonders: game
            .world
            .wonders
            .values()
            .filter(|&&city| game.cities.get(city).is_some_and(|c| c.owner == actor))
            .count() as u64,
        great_people: game
            .systems
            .culture
            .people
            .iter()
            .filter(|person| person.owner == actor)
            .count() as u64,
        founded_religion: religion.is_some(),
        beliefs: religion.map_or(0, |(_, religion)| religion.beliefs.len() as u64),
        technologies: player.technologies.len() as u64
            + u64::from(
                ResearchKind::Technology
                    .track(player)
                    .additional_completions,
            ),
        civics: player.civics.len() as u64
            + u64::from(ResearchKind::Civic.track(player).additional_completions),
        era_score: player.era_score.max(0) as u64,
        ..ScoreBreakdown::default()
    };
    for (id, city) in game.cities.iter() {
        if city.owner == actor {
            score.cities += 1;
            score.population += u64::from(city.population);
            score.buildings += u64::from(crate::capital::has_palace(game, id));
            for (district_id, district) in city
                .districts
                .iter()
                .filter_map(|&id| game.districts.get(id).map(|district| (id, district)))
            {
                if !crate::production::district_completed(district) {
                    continue;
                }
                score.districts += 1;
                score.unique_districts += u64::from(
                    rules
                        .unique_content
                        .get(&district.kind)
                        .is_some_and(|content| content.kind == ContentKind::District),
                );
                score.buildings += district
                    .buildings
                    .iter()
                    .chain(
                        game.systems
                            .tactics
                            .pillaged_buildings
                            .get(&district_id)
                            .into_iter()
                            .flatten(),
                    )
                    .filter(|building| building.as_str() != "palace")
                    .count() as u64;
            }
        } else if let Some((religion, _)) = religion
            && crate::religion::majority(city) == Some(religion)
        {
            score.foreign_religious_cities += 1;
        }
    }
    Some(score)
}
