use super::*;
use crate::model::DistrictKind;
use crate::{culture::Class, research::ResearchKind, standard_rules::definition_order};

enum Candidates {
    Fixed(Quest),
    Draw(Vec<Quest>),
}

impl Candidates {
    fn pool(quests: impl Iterator<Item = Quest>) -> Option<Self> {
        let quests: Vec<_> = quests.collect();
        (!quests.is_empty()).then_some(Self::Draw(quests))
    }

    fn kind(&self) -> StockQuestKind {
        let quest = match self {
            Self::Fixed(quest) => quest,
            Self::Draw(quests) => &quests[0],
        };
        quest.stock_kind().unwrap()
    }

    fn pick(self, rng: &mut crate::rng::Rng) -> Quest {
        match self {
            Self::Fixed(quest) => quest,
            Self::Draw(mut quests) => {
                let index = rng.below(quests.len() as u32).unwrap() as usize;
                quests.swap_remove(index)
            }
        }
    }
}

pub(super) fn retry_at_world_era(rules: &Ruleset, game: &mut Game) {
    let issuers: Vec<_> = game.systems.diplomacy.city_states.keys().copied().collect();
    let majors: Vec<_> = game
        .players
        .iter()
        .filter_map(|(id, player)| (player.alive && player.kind == PlayerKind::Major).then_some(id))
        .collect();
    for issuer in issuers {
        for &major in &majors {
            attempt_issue(rules, game, issuer, major);
        }
    }
}

pub(super) fn attempt_issue(rules: &Ruleset, game: &mut Game, issuer: PlayerId, major: PlayerId) {
    let Some(player) = quest_major_recipient(game, major) else {
        return;
    };
    let Some(state) = game.systems.diplomacy.city_states.get(&issuer) else {
        return;
    };
    if !game
        .players
        .get(issuer)
        .is_some_and(|player| player.alive && player.kind == PlayerKind::CityState)
        || !contact(game, issuer, major)
        || crate::systems::is_at_war(game, issuer, major)
        || state.quests.contains_key(&major)
    {
        return;
    }
    let content = civilization::ContentAccess::new(rules, player);
    let previous_kind = game
        .systems
        .diplomacy
        .last_completed_stock_quest
        .get(&issuer)
        .and_then(|recipients| recipients.get(&major))
        .copied();
    let mut available: Vec<_> = [
        conversion(game, issuer, major, player).map(Candidates::Fixed),
        (!has_active_route_to(game, major, issuer)).then_some(Candidates::Fixed(Quest::TradeRoute)),
        has_nearby_outpost(game, issuer).then_some(Candidates::Fixed(Quest::ClearBarbarianOutpost)),
        Candidates::pool(definition_order::unit_entries(&rules.units).filter_map(
            |(key, definition)| {
                train_unit_quest_eligible(&content, key, definition)
                    .then(|| Quest::TrainUnit(key.clone()))
            },
        )),
        Candidates::pool(
            definition_order::district_entries(&rules.districts).filter_map(
                |(kind, definition)| {
                    can_request_district(rules, game, major, &content, kind, definition)
                        .then(|| Quest::ConstructDistrict(kind))
                },
            ),
        ),
        Candidates::pool(boosts(rules, player, ResearchKind::Technology)),
        Candidates::pool(boosts(rules, player, ResearchKind::Civic)),
        Candidates::pool(Class::ALL.into_iter().filter_map(|class| {
            (crate::culture::eligible_to_earn_person(rules, game, major, class)
                && crate::culture::candidate(game, class)
                    .is_some_and(|person| person.era as u8 <= player.era as u8 + 1))
            .then_some(Quest::RecruitGreatPerson(class))
        })),
    ]
    .into_iter()
    .flatten()
    .filter(|candidates| Some(candidates.kind()) != previous_kind)
    .collect();
    if available.is_empty() {
        return;
    }
    let rng = &mut game.rng.gameplay;
    let index = rng.native_below(available.len() as u16) as usize;
    let quest = available.swap_remove(index).pick(rng);
    game.systems
        .diplomacy
        .city_states
        .get_mut(&issuer)
        .unwrap()
        .quests
        .insert(major, quest);
}

fn capital(game: &Game, issuer: PlayerId) -> Option<(CityId, &City)> {
    let id = game.players.get(issuer)?.capital?;
    let city = game.cities.get(id).filter(|city| city.owner == issuer)?;
    Some((id, city))
}

pub(super) fn near_capital(game: &Game, issuer: PlayerId, plot: PlotId) -> bool {
    capital(game, issuer)
        .and_then(|(_, city)| game.board.distance(city.plot, plot))
        .is_some_and(|distance| distance <= 5)
}

pub(super) fn has_nearby_outpost(game: &Game, issuer: PlayerId) -> bool {
    game.world
        .camps
        .keys()
        .any(|&plot| near_capital(game, issuer, plot))
}

fn conversion(game: &Game, issuer: PlayerId, major: PlayerId, player: &Player) -> Option<Quest> {
    let faith = player.religion?;
    let (_, city) = capital(game, issuer)?;
    (game.world.religions.get(faith)?.founder == major
        && crate::religion::majority(city) != Some(faith))
    .then_some(Quest::ConvertCityStateReligion(faith))
}

pub(super) fn complete_religion(
    rules: &Ruleset,
    game: &mut Game,
    issuer: PlayerId,
    city: CityId,
    faith: ReligionId,
) {
    if !capital(game, issuer).is_some_and(|(capital, state)| {
        capital == city && crate::religion::majority(state) == Some(faith)
    }) {
        return;
    }
    let Some(founder) = game
        .world
        .religions
        .get(faith)
        .map(|religion| religion.founder)
    else {
        return;
    };
    complete_quest(
        rules,
        game,
        issuer,
        founder,
        &Quest::ConvertCityStateReligion(faith),
    );
}

fn can_request_district(
    rules: &Ruleset,
    game: &Game,
    major: PlayerId,
    content: &civilization::ContentAccess<'_>,
    key: DistrictKind,
    definition: &crate::rules::DistrictDef,
) -> bool {
    use civilization::traits::{Trait, has};
    let player = content.player;
    let requirements = &definition.requirements;
    let technology = requirements
        .technology
        .as_ref()
        .and_then(|key| rules.technologies.get(key));
    let civic = requirements
        .civic
        .as_ref()
        .and_then(|key| rules.civics.get(key));
    definition.specialty
        && content.available(ContentKind::District, key.as_str())
        && civilization::complete::validate_new_district_owner(
            rules,
            key,
            has(rules, player, Trait::ReligiousConvert),
        )
        .is_ok()
        && technology.is_none_or(|tech| tech.era <= player.era)
        && civic.is_none_or(|civic| civic.era <= player.era)
        && (!matches!(
            key,
            DistrictKind::GovernmentPlaza | DistrictKind::DiplomaticQuarter
        ) || !game.districts.iter().any(|(_, district)| {
            district.kind == key
                && game
                    .cities
                    .get(district.city)
                    .is_some_and(|city| city.owner == major)
        }))
}

fn boosts<'a>(
    rules: &'a Ruleset,
    player: &'a Player,
    kind: ResearchKind,
) -> impl Iterator<Item = Quest> + 'a {
    use crate::research_boosts::catalog::stock_boost_percent;
    let (catalog, order) = match kind {
        ResearchKind::Technology => (&rules.technologies, definition_order::TECHNOLOGIES),
        ResearchKind::Civic => (&rules.civics, definition_order::CIVICS),
    };
    definition_order::entries(catalog, order).filter_map(move |(key, definition)| {
        (definition.era == player.era
            && stock_boost_percent(kind, key).is_some()
            && kind.can_receive_boost(player, key))
        .then(|| match kind {
            ResearchKind::Technology => Quest::BoostTechnology(key.clone()),
            ResearchKind::Civic => Quest::BoostCivic(key.clone()),
        })
    })
}
