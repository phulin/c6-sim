use super::*;

pub(crate) struct WorkRelocation {
    first: (u32, Slot),
    second: Option<(u32, Slot)>,
}

impl WorkRelocation {
    pub(crate) fn prepare(game: &Game, actor: PlayerId, command: &Command) -> Result<Self, String> {
        living_major(game, actor)?;
        let plan = match command {
            Command::MoveWork { work, to } => Self::plan_move(game, actor, *work, to),
            Command::SwapWorks { first, second } => Self::plan_swap(game, actor, *first, *second),
            _ => None,
        };
        plan.ok_or_else(|| COMMAND_PREREQUISITES.into())
    }

    fn plan_move(game: &Game, actor: PlayerId, id: u32, to: &Slot) -> Option<Self> {
        let work = active_work(game, id)?;
        (work.location.owner(game) == Some(actor)
            && slot_valid(game, actor, to, work.kind)
            && free(game, to)
            && unlocked(game, id, work))
        .then(|| Self {
            first: (id, to.clone()),
            second: None,
        })
    }

    fn plan_swap(game: &Game, actor: PlayerId, first: u32, second: u32) -> Option<Self> {
        if first == second {
            return None;
        }
        let a = active_work(game, first)?;
        let b = active_work(game, second)?;
        let a_slot = a.location.slot()?;
        let b_slot = b.location.slot()?;
        (slot_valid(game, actor, a_slot, b.kind)
            && slot_valid(game, actor, b_slot, a.kind)
            && unlocked(game, first, a)
            && unlocked(game, second, b))
        .then(|| Self {
            first: (first, b_slot.clone()),
            second: Some((second, a_slot.clone())),
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let state = &mut game.systems.culture;
        for (id, slot) in std::iter::once(self.first).chain(self.second) {
            state.works[id as usize].location = slot.into();
            state.work_created_turn.insert(id, game.turn);
        }
        complete_action(rules, game)
    }
}

/// Art has a ten-turn placement lock; artifacts must leave a full museum.
pub fn work_move_allowed(game: &Game, id: u32) -> bool {
    active_work(game, id).is_some_and(|work| unlocked(game, id, work))
}

pub(super) fn active_work(game: &Game, id: u32) -> Option<&Work> {
    let state = &game.systems.culture;
    state
        .works
        .get(id as usize)
        .filter(|_| !state.destroyed_works.contains(&id))
}

pub(crate) fn owned_work(game: &Game, actor: PlayerId, id: u32) -> Option<&Work> {
    active_work(game, id).filter(|work| work.location.owner(game) == Some(actor))
}

fn unlocked(game: &Game, id: u32, work: &Work) -> bool {
    let state = &game.systems.culture;
    passes_placement_lock(id, work, game.turn, &state.work_created_turn, |source| {
        state
            .works
            .iter()
            .enumerate()
            .filter(|(index, other)| {
                !state.destroyed_works.contains(&(*index as u32))
                    && other
                        .location
                        .slot()
                        .is_some_and(|slot| slot.city == source.city && slot.owner == source.owner)
            })
            .count()
            == slots(game, source.city)
                .iter()
                .filter(|slot| slot.owner == source.owner)
                .count()
    })
}

pub(super) fn passes_placement_lock(
    id: u32,
    work: &Work,
    turn: u32,
    placed_turns: &BTreeMap<u32, u32>,
    museum_full: impl FnOnce(&Slot) -> bool,
) -> bool {
    match work.kind {
        WorkKind::Art(_) => placed_turns
            .get(&id)
            .is_none_or(|&placed| turn.saturating_sub(placed) >= 10),
        WorkKind::Artifact => match &work.location {
            WorkLocation::Slotted(slot) => museum_full(slot),
            WorkLocation::Reserve { .. } => true,
            WorkLocation::CarriedByArchaeologist { .. } => false,
        },
        _ => true,
    }
}
