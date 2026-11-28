//! External choices derived exclusively from the observer's immutable knowledge.
use super::*;
use crate::model::UnitKind;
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

fn escape_options<'a>(
    id: UnitId,
    assessment: &'a assessment::Assessment<'_>,
) -> impl Iterator<Item = Command> + 'a {
    ESCAPE_ROUTES
        .into_iter()
        .filter(|&route| assessment.escape(route).is_ok())
        .map(move |route| Command::Escape { spy: id, route })
}

fn escape_pending(spy: &Spy) -> bool {
    matches!(spy.status, MissionState::EscapeChoice { .. })
}

fn spy_options<'a>(
    id: UnitId,
    spy: Option<&Spy>,
    placed: bool,
    assessment: assessment::Assessment<'a>,
    promotions: impl FnOnce(&Spy) -> Vec<Command>,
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
                escape_options(id, &assessment).collect(),
                false,
                vec![Obligation::SpyEscape(id)],
            );
            return out;
        }
        if !can_recall(spy) {
            return out;
        }
        if placed {
            add(vec![Command::Recall { spy: id }], false, vec![]);
        }
    }
    if travel::idle(spy) {
        if let Some(spy) = spy.filter(|s| s.promotion_pending) {
            add(promotions(spy), false, vec![]);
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
        let districts = if owner == spy.owner {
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
                        .filter(|d| definition.district == Some(d.kind))
                        .map(|d| Some(d.district)),
                );
            for district in candidates {
                if assessment.can_offer(definition.mission, district) {
                    starts.push(Command::Start {
                        spy: id,
                        mission: definition.mission,
                        district,
                    });
                }
            }
        }
        add(starts, owner != spy.owner, vec![]);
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
            .filter(|unit| unit.owner == self.actor && unit.kind == UnitKind::Spy)
    }

    fn own_agent(&self, id: UnitId) -> Option<&'a Spy> {
        self.spies().get(&id).filter(|spy| spy.owner == self.actor)
    }

    fn can_deploy(&self, id: UnitId, spy: Option<&Spy>) -> bool {
        self.unit(id)
            .is_some_and(|unit| travel::deployment_readiness(self.rules, unit, spy).is_ok())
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
        assessment::Assessment::borrowed(self.rules, self.game, self.actor, self.player, id, spy)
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
        let placed = self.unit(id).is_some();
        let mut out = if spy.is_some() || placed {
            spy_options(
                id,
                spy,
                placed,
                self.assessment(id, spy),
                |spy| {
                    promotion_choices(self.rules, self.game, id, spy)
                        .map(|promotion| Command::Promote { spy: id, promotion })
                        .collect()
                },
                || {
                    if !self.can_deploy(id, spy) {
                        return Vec::new();
                    }
                    self.map().destination_ids(self.rules).collect()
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
        if !self.enabled() {
            return Vec::new();
        }
        escape_options(id, &self.assessment(id, self.own_agent(id))).collect()
    }

    pub(crate) fn allows(&self, command: &Command) -> bool {
        if !self.enabled() {
            return false;
        }
        let id = command.spy();
        let spy = self.own_agent(id);
        match *command {
            Command::Travel { city, .. } => {
                self.can_deploy(id, spy) && self.map().can_target(self.rules, city)
            }
            Command::Start {
                mission, district, ..
            } => self.assessment(id, spy).start(mission, district).is_ok(),
            Command::Recall { .. } => self.unit(id).is_some() && spy.is_some_and(can_recall),
            Command::Escape { route, .. } => self.assessment(id, spy).escape(route).is_ok(),
            Command::Promote { promotion, .. } => spy.is_some_and(|spy| {
                travel::idle(Some(spy))
                    && promotion_choices(self.rules, self.game, id, spy)
                        .any(|choice| choice == promotion)
            }),
            Command::Release { .. } => self.holds(id),
        }
    }

    pub(crate) fn travel_quote(&self, id: UnitId, city: CityId) -> Option<TravelQuote> {
        let unit = self.unit(id)?;
        let spy = self.own_agent(id);
        if !self.enabled() || travel::deployment_readiness(self.rules, unit, spy).is_err() {
            return None;
        }
        self.map().quote_for(self.rules, unit, spy, city)
    }
}
