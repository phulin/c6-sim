//! Gathering Storm-inspired turn-limit scoring over authoritative game state.

use crate::{
    civilization::ContentKind,
    ids::PlayerId,
    model::{City, Game, PlayerKind},
    research::ResearchKind,
    rules::Ruleset,
};
use std::collections::BTreeMap;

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

/// A full-state diagnostic query for surviving major players.
pub fn score_breakdown(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<ScoreBreakdown> {
    let player = game.players.get(actor)?;
    let mut score = scoring_breakdowns(rules, game, [actor]).remove(&actor)?;
    score.territory = game
        .board
        .plots
        .iter()
        .filter(|plot| plot.owner == Some(actor))
        .count() as u64;
    if score.founded_religion
        && let Some(religion) = player.religion.and_then(|id| game.world.religions.get(id))
    {
        score.beliefs = religion.beliefs.len() as u64;
    }
    Some(score)
}

/// Score inputs shared by World Rankings and turn-limit adjudication.
pub(crate) fn scoring_breakdowns(
    rules: &Ruleset,
    game: &Game,
    actors: impl IntoIterator<Item = PlayerId>,
) -> BTreeMap<PlayerId, ScoreBreakdown> {
    let mut founders = BTreeMap::new();
    let mut scores = BTreeMap::new();
    for actor in actors {
        let Some(player) = game
            .players
            .get(actor)
            .filter(|p| p.alive && p.kind == PlayerKind::Major)
        else {
            continue;
        };
        let religion = player.religion.filter(|&id| {
            game.world
                .religions
                .get(id)
                .is_some_and(|religion| religion.founder == actor)
        });
        if let Some(religion) = religion {
            founders.insert(religion, actor);
        }
        scores.insert(
            actor,
            ScoreBreakdown {
                founded_religion: religion.is_some(),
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
            },
        );
    }
    if scores.is_empty() {
        return scores;
    }
    for &city in game.world.wonders.values() {
        if let Some(city) = game.cities.get(city)
            && let Some(score) = scores.get_mut(&city.owner)
        {
            score.wonders += 1;
        }
    }
    for person in &game.systems.culture.people {
        if let Some(score) = scores.get_mut(&person.owner) {
            score.great_people += 1;
        }
    }
    for (id, city) in game.cities.iter() {
        if let Some(score) = scores.get_mut(&city.owner) {
            score.cities += 1;
            score.population += u64::from(city.population);
            score.buildings += u64::from(crate::capital::has_palace(game, id));
            score.count_districts(rules, game, city);
        }
        if !founders.is_empty()
            && let Some(founder) = crate::religion::majority(city).and_then(|id| founders.get(&id))
            && *founder != city.owner
            && let Some(score) = scores.get_mut(founder)
        {
            score.foreign_religious_cities += 1;
        }
    }
    scores
}

impl ScoreBreakdown {
    fn count_districts(&mut self, rules: &Ruleset, game: &Game, city: &City) {
        for district in city
            .districts
            .iter()
            .filter_map(|&id| game.districts.get(id))
            .filter(|district| crate::production::district_completed(district))
        {
            self.districts += 1;
            self.unique_districts += u64::from(
                rules
                    .unique_content
                    .get(&district.kind)
                    .is_some_and(|content| content.kind == ContentKind::District),
            );
            self.buildings += district
                .buildings
                .installed()
                .filter(|building| building.as_str() != "palace")
                .count() as u64;
        }
    }
}
