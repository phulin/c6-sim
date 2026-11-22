//! External choices derived exclusively from the observer's immutable knowledge.
use super::*;
use crate::{
    action_space::{ActionFamily, Availability, Family},
    engine::Obligation,
};

const ESCAPE_ROUTES: [EscapeRoute; 4] = [
    EscapeRoute::Foot,
    EscapeRoute::Vehicle,
    EscapeRoute::Boat,
    EscapeRoute::Air,
];

fn family(commands: Vec<Command>, conditional: bool, resolves: Vec<Obligation>) -> Family {
    Family {
        choices: ActionFamily::Espionage(commands),
        availability: if conditional {
            Availability::Conditional {
                reason: "Mission depends on continued target control and undisclosed defenses or inventory".into(),
            }
        } else {
            Availability::Known
        },
        resolves,
    }
}

fn escape_options(id: UnitId, spy: &Spy) -> impl Iterator<Item = Command> + '_ {
    ESCAPE_ROUTES
        .into_iter()
        .filter(|&route| knows_escape_route(spy, route))
        .map(move |route| Command::Escape { spy: id, route })
}

fn escape_pending(spy: &Spy) -> bool {
    matches!(spy.status, MissionState::EscapeChoice { .. })
}

fn spy_options<'a>(
    actor: PlayerId,
    id: UnitId,
    spy: Option<&Spy>,
    assessment: impl FnOnce() -> assessment::Assessment<'a>,
    unrestricted: impl FnOnce() -> bool,
    destinations: impl FnOnce() -> Vec<CityId>,
    own_districts: impl FnOnce(CityId) -> Vec<DistrictId>,
) -> Vec<Family> {
    let mut out = Vec::new();
    let mut add = |commands: Vec<Command>, conditional, resolves| {
        if !commands.is_empty() {
            out.push(family(commands, conditional, resolves));
        }
    };
    if let Some(spy) = spy {
        if escape_pending(spy) {
            add(
                escape_options(id, spy).collect(),
                false,
                vec![Obligation::SpyEscape(id)],
            );
            return out;
        }
        if !can_recall(spy) {
            return out;
        }
        add(vec![Command::Recall { spy: id }], false, vec![]);
    }
    if travel::idle(spy) {
        if let Some(spy) = spy.filter(|s| s.promotion_pending) {
            add(
                promotion_choices(spy, unrestricted())
                    .map(|promotion| Command::Promote { spy: id, promotion })
                    .collect(),
                false,
                vec![],
            );
        }
        add(
            destinations()
                .into_iter()
                .map(|city| Command::Travel { spy: id, city })
                .collect(),
            true,
            vec![],
        );
    }
    if let Some(spy) = spy
        && let MissionState::Ready { city, owner } = spy.status
    {
        let assessment = assessment();
        let districts = if owner == actor {
            own_districts(city)
        } else {
            Vec::new()
        };
        let mut starts = Vec::new();
        for definition in MISSIONS {
            // Enumerate only mission-shaped candidates; assessment owns permission.
            let candidates = std::iter::once(None)
                .filter(|_| definition.district.is_none())
                .chain(
                    districts
                        .iter()
                        .copied()
                        .filter(|_| definition.mission == Mission::Counterspy)
                        .map(Some),
                )
                .chain(
                    spy.intel
                        .iter()
                        .filter(|d| definition.district == Some(d.kind.as_str()))
                        .map(|d| Some(d.district)),
                );
            for district in candidates {
                if assessment.start(definition.mission, district).is_ok() {
                    starts.push(Command::Start {
                        spy: id,
                        mission: definition.mission,
                        district,
                    });
                }
            }
        }
        add(starts, owner != actor, vec![]);
    }
    out
}

pub fn action_options(_rules: &Ruleset, o: &crate::visibility::Observation) -> Vec<Family> {
    if !o.player.alive || o.player.kind != PlayerKind::Major {
        return vec![];
    }
    // Current visible/owned control overrides remembered plot facts.
    let mut hosts: BTreeMap<_, _> = o
        .known_tiles
        .values()
        .filter_map(|p| p.city.map(|city| (city, p.owner)))
        .collect();
    hosts.extend(o.cities.iter().map(|(city, c)| (*city, Some(c.owner))));
    // Newly produced spies can deploy before their first upkeep registration.
    let ids: BTreeSet<_> = o
        .units
        .iter()
        .filter(|(_, u)| u.owner == o.player_id && u.kind == "spy")
        .map(|(id, _)| *id)
        .chain(o.espionage.agents.keys().copied())
        .collect();
    let mut out = Vec::new();
    for id in ids {
        let spy = o.espionage.agents.get(&id);
        if spy.is_some_and(|s| s.owner != o.player_id) {
            continue;
        }
        out.extend(spy_options(
            o.player_id,
            id,
            spy,
            || assessment::Assessment::observed(o, id, &hosts),
            || o.espionage.unrestricted_promotions,
            || {
                o.espionage
                    .travel_quotes
                    .get(&id)
                    .into_iter()
                    .flat_map(|quotes| quotes.keys().copied())
                    .collect()
            },
            |city| {
                o.owned_districts
                    .iter()
                    .filter(|(_, district)| district.city == city)
                    .map(|(id, _)| *id)
                    .collect()
            },
        ));
    }
    if !o.espionage.prisoners.is_empty() {
        out.push(family(
            o.espionage
                .prisoners
                .keys()
                .map(|&spy| Command::Release { spy })
                .collect(),
            false,
            vec![],
        ));
    }
    out
}

/// Owned spies and disclosed destinations, borrowed from the actor's knowledge.
pub(crate) struct Borrowed<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
}

impl<'a> Borrowed<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
    ) -> Self {
        Self {
            rules,
            game,
            actor,
            player,
        }
    }

    fn enabled(&self) -> bool {
        self.player.alive && self.player.kind == PlayerKind::Major
    }

    fn spies(&self) -> &'a BTreeMap<UnitId, Spy> {
        &self.game.systems.espionage.spies
    }

    fn unit(&self, id: UnitId) -> Option<&'a Unit> {
        self.game
            .units
            .get(id)
            .filter(|unit| unit.owner == self.actor && unit.kind == "spy")
    }

    fn own_agent(&self, id: UnitId) -> Option<&'a Spy> {
        self.spies().get(&id).filter(|spy| spy.owner == self.actor)
    }

    fn holds(&self, id: UnitId) -> bool {
        self.spies()
            .get(&id)
            .is_some_and(|spy| holds_prisoner(self.actor, spy))
    }

    fn map(&self) -> travel::Map<'a> {
        travel::Map::new(self.game, self.actor).expect("known player")
    }

    fn assessment(&self, id: UnitId, spy: Option<&'a Spy>) -> assessment::Assessment<'a> {
        assessment::Assessment::borrowed(self.game, self.actor, self.player, id, spy)
    }

    pub(crate) fn ids(&self) -> BTreeSet<UnitId> {
        if !self.enabled() {
            return BTreeSet::new();
        }
        self.player
            .units
            .iter()
            .copied()
            .filter(|&id| self.unit(id).is_some())
            .chain(self.spies().iter().filter_map(|(&id, spy)| {
                (spy.owner == self.actor || holds_prisoner(self.actor, spy)).then_some(id)
            }))
            .collect()
    }

    pub(crate) fn optional_ids(&self) -> BTreeSet<UnitId> {
        let mut ids = self.ids();
        ids.retain(|&id| self.holds(id) || self.own_agent(id).is_none_or(can_recall));
        ids
    }

    pub(crate) fn options(&self, id: UnitId) -> Vec<Family> {
        if !self.enabled() {
            return Vec::new();
        }
        let spy = self.own_agent(id);
        let mut out = if spy.is_some() || self.unit(id).is_some() {
            spy_options(
                self.actor,
                id,
                spy,
                || self.assessment(id, spy),
                || all_promotions(self.rules, self.game, self.actor),
                || {
                    if self.unit(id).is_none() {
                        return Vec::new();
                    }
                    self.map().destination_ids().collect()
                },
                |city| {
                    let mut districts: Vec<_> = self
                        .game
                        .cities
                        .get(city)
                        .filter(|host| host.owner == self.actor)
                        .into_iter()
                        .flat_map(|host| &host.districts)
                        .copied()
                        .collect();
                    districts.sort_unstable();
                    districts
                },
            )
        } else {
            Vec::new()
        };
        if self.holds(id) {
            out.push(family(vec![Command::Release { spy: id }], false, vec![]));
        }
        out
    }

    pub(crate) fn escape_options(&self, id: UnitId) -> Vec<Command> {
        self.own_agent(id)
            .filter(|spy| self.enabled() && escape_pending(spy))
            .map_or_else(Vec::new, |spy| escape_options(id, spy).collect())
    }

    pub(crate) fn allows(&self, command: &Command) -> bool {
        if !self.enabled() {
            return false;
        }
        let id = command.spy();
        let spy = self.own_agent(id);
        match *command {
            Command::Travel { city, .. } => {
                travel::idle(spy) && self.unit(id).is_some() && self.map().can_target(city)
            }
            Command::Start {
                mission, district, ..
            } => self.assessment(id, spy).start(mission, district).is_ok(),
            Command::Recall { .. } => spy.is_some_and(can_recall),
            Command::Escape { route, .. } => {
                spy.is_some_and(|spy| escape_pending(spy) && knows_escape_route(spy, route))
            }
            Command::Promote { promotion, .. } => spy.is_some_and(|spy| {
                travel::idle(Some(spy))
                    && promotion_choices(spy, all_promotions(self.rules, self.game, self.actor))
                        .any(|choice| choice == promotion)
            }),
            Command::Release { .. } => self.holds(id),
        }
    }

    pub(crate) fn travel_quote(&self, id: UnitId, city: CityId) -> Option<TravelQuote> {
        let unit = self.unit(id)?;
        let spy = self.own_agent(id);
        if !self.enabled() || !travel::idle(spy) {
            return None;
        }
        self.map().quote_for(unit, spy, city)
    }
}
