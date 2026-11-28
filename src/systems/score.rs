//! Gathering Storm turn-limit scoring over authoritative game state.

use crate::{
    civilization::{self, ContentKind},
    ids::PlayerId,
    model::{City, DistrictKind, Game, Player, PlayerKind},
    research::ResearchKind,
    rules::Ruleset,
};
use std::collections::BTreeMap;

/// Counts used to derive a civilization's score from a full game snapshot.
/// Territory and whether a religion was founded are diagnostic counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScoreBreakdown {
    pub cities: u64,
    pub population: u64,
    pub territory: u64,
    /// Completed districts that require population.
    pub districts: u64,
    /// Extra counts from replacing a district that requires population.
    pub unique_districts: u64,
    /// Installed buildings, including the Palace and world wonders.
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
        5 * self.beliefs + 2 * self.foreign_religious_cities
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
}

/// A full-state diagnostic query for surviving major players.
pub fn score_breakdown(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<ScoreBreakdown> {
    let mut score = scoring_breakdowns(rules, game, [actor]).remove(&actor)?;
    score.territory = game
        .board
        .plots
        .iter()
        .filter(|plot| plot.owner == Some(actor))
        .count() as u64;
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
        let religion = player.religion.and_then(|id| {
            let religion = game.world.religions.get(id)?;
            (religion.founder == actor).then_some((id, religion))
        });
        if let Some((id, _)) = religion {
            founders.insert(id, actor);
        }
        scores.insert(
            actor,
            ScoreBreakdown {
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
            score.buildings += 1;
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
            let owner = game
                .players
                .get(city.owner)
                .expect("scored city owner exists");
            score.count_districts(rules, game, owner, city);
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
    fn count_districts(&mut self, rules: &Ruleset, game: &Game, owner: &Player, city: &City) {
        for district in city
            .districts
            .iter()
            .filter_map(|&id| game.districts.get(id))
            .filter(|district| crate::production::district_completed(district))
        {
            self.districts += u64::from(
                rules
                    .districts
                    .get(district.kind)
                    .is_some_and(|def| def.specialty),
            );
            self.unique_districts += u64::from(
                rules
                    .unique_content
                    .get(district.kind.as_str())
                    .filter(|content| content.kind == ContentKind::District)
                    .and_then(|content| content.replaces.as_deref())
                    .is_some_and(|base| {
                        DistrictKind::from_key(base)
                            .and_then(|base| rules.districts.get(base))
                            .is_some_and(|def| def.specialty)
                            && civilization::replacement_for(
                                rules,
                                owner,
                                ContentKind::District,
                                base,
                            ) == district.kind.as_str()
                    }),
            );
            self.buildings += district
                .buildings
                .installed()
                .filter(|building| building.as_str() != "palace")
                .count() as u64;
        }
    }
}
