use super::*;

pub(super) fn governor_options(o: &PlayerObservation, out: &mut Vec<Family>) {
    for kind in GovernorKind::ALL {
        governor_families(
            out,
            &o.player,
            o.turn,
            kind,
            o.cities.iter().map(|(id, city)| (*id, city)),
            |city, c| {
                let own = c.owner == o.player_id && c.owned.is_some();
                let known_peaceful_host = o
                    .known_players
                    .get(&c.owner)
                    .filter(|p| {
                        p.alive
                            && !p.at_war
                            && o.known_tiles
                                .get(&c.plot)
                                .is_some_and(|plot| plot.city == Some(city))
                    })
                    .map(|p| (p.kind, c.capital));
                governor_destination(kind, own, known_peaceful_host)
            },
        );
    }
}

pub(super) fn governor_destination(
    kind: GovernorKind,
    own: bool,
    known_peaceful_host: Option<(PlayerKind, bool)>,
) -> Option<Admission> {
    if !eligible_governor_destination(kind, own, known_peaceful_host) {
        return None;
    }
    Some(if own || kind == GovernorKind::Amani {
        Admission::Known
    } else {
        Admission::Conditional("Foreign Ibrahim assignment requires the target's current capital")
    })
}

pub(super) fn governor_admission(
    player: &Player,
    turn: u32,
    command: &Command,
    destination: impl FnOnce(GovernorKind, CityId) -> Option<Admission>,
) -> Option<Admission> {
    let kind = match *command {
        Command::AppointGovernor { kind, .. }
        | Command::AssignGovernor { kind, .. }
        | Command::PromoteGovernor { kind, .. } => kind,
        _ => return None,
    };
    check_governor_leader(&player.leader, kind).ok()?;
    let governor = player
        .governors
        .iter()
        .find(|governor| governor.kind == kind.key());
    let titles = player.governor_titles;
    match *command {
        Command::AppointGovernor { city, .. } => {
            check_appointment(titles, governor.is_some()).ok()?;
            destination(kind, city)
        }
        Command::AssignGovernor { city, .. } => {
            check_assignment(governor?, turn, city).ok()?;
            city.map_or(Some(Admission::Known), |city| destination(kind, city))
        }
        Command::PromoteGovernor { promotion, .. } => {
            check_promotion(governor?, titles, promotion).ok()?;
            Some(Admission::Known)
        }
        _ => unreachable!("expected a governor command"),
    }
}

pub(super) fn governor_families<T>(
    out: &mut Vec<Family>,
    player: &Player,
    turn: u32,
    kind: GovernorKind,
    cities: impl IntoIterator<Item = (CityId, T)>,
    mut destination: impl FnMut(CityId, T) -> Option<Admission>,
) {
    if check_governor_leader(&player.leader, kind).is_err() {
        return;
    }
    let appointed = player.governors.iter().any(|g| g.kind == kind.key());
    if appointed {
        let unassign = Command::AssignGovernor { kind, city: None };
        if let Some(admission) = governor_admission(player, turn, &unassign, |_, _| None) {
            finite(out, unassign, admission.into_availability());
        }
        if player.governor_titles != 0 {
            for promotion in Promotion::ALL {
                let command = Command::PromoteGovernor { kind, promotion };
                if let Some(admission) = governor_admission(player, turn, &command, |_, _| None) {
                    finite(out, command, admission.into_availability());
                }
            }
        }
    } else if player.governor_titles == 0 {
        return;
    }
    for (city, facts) in cities {
        let command = if appointed {
            Command::AssignGovernor {
                kind,
                city: Some(city),
            }
        } else {
            Command::AppointGovernor { kind, city }
        };
        if let Some(admission) =
            governor_admission(player, turn, &command, |_, id| destination(id, facts))
        {
            finite(out, command, admission.into_availability());
        }
    }
}
