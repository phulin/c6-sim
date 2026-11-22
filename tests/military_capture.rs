#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    diplomacy,
    engine::{self, AttackMode, AttackTarget, Command, Error, Simulator},
    ids::*,
    model::{City, Player, PlayerKind, StandingOrder, Terrain, WonderLayout, WonderSite},
    production::ConstructionStatus,
    systems::{CaptureDisposition, SystemCommand},
};
use support::{activate, attack, center, fixture, unit};

fn capture(sim: &mut Simulator, actor: PlayerId, city: CityId) -> UnitId {
    let target = sim.game.cities.get_mut(city).unwrap();
    target.hp = 1;
    let plot = target.plot;
    let from = sim.game.board.neighbors(plot)[0];
    let attacker = unit(sim, actor.0, "warrior", from);
    activate(sim, actor);
    sim.execute(
        actor,
        attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, actor);
    attacker
}

fn keep(sim: &mut Simulator, actor: PlayerId, city: CityId) {
    sim.execute(
        actor,
        Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Keep,
        }),
    )
    .unwrap();
}

fn add_major(sim: &mut Simulator) -> PlayerId {
    sim.game.players.insert(Player {
        kind: PlayerKind::Major,
        alive: true,
        civilization: "rome".into(),
        leader: "trajan".into(),
        government: "chiefdom".into(),
        government_history: c6_sim::government::initial_history("chiefdom"),
        ..Default::default()
    })
}

#[test]
fn military_capture_sets_foreign_founded_city_loyalty_before_disposition() {
    let (mut sim, _, city, _, _) = fixture();
    let actor = PlayerId(0);
    let founder = PlayerId(1);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .set_loyalty_units(23 * City::LOYALTY_SCALE + 111);
    diplomacy::add_grievances(&mut sim.game, founder, actor, 100, "war grievance");

    capture(&mut sim, actor, city);

    let captured = sim.game.cities.get(city).unwrap();
    assert!(!captured.occupied);
    assert_eq!(captured.loyalty_units(), 50 * City::LOYALTY_SCALE);
    assert_eq!(diplomacy::loyalty_yield_percent(&sim.game, city), -50);
    assert!(diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances < 0);
    assert!(sim.game.systems.pending_captures.contains_key(&city));

    sim.execute(
        actor,
        Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Liberate,
        }),
    )
    .unwrap();
    let liberated = sim.game.cities.get(city).unwrap();
    assert_eq!(liberated.owner, liberated.founder);
    assert!(!liberated.occupied);
    assert_eq!(liberated.loyalty_units(), City::MAX_LOYALTY_UNITS);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances,
        0
    );
}

#[test]
fn liberation_revives_the_founder_only_after_transfer_preparation_succeeds() {
    let (mut sim, home, first_city, _, _) = fixture();
    let (actor, founder) = (PlayerId(0), PlayerId(1));
    let city = sim.game.players.get(founder).unwrap().cities[1];
    capture(&mut sim, actor, first_city);
    keep(&mut sim, actor, first_city);
    capture(&mut sim, actor, city);
    assert!(!sim.game.players.get(founder).unwrap().alive);
    assert_eq!(
        sim.game.players.get(actor).unwrap().cities,
        [home, first_city, city]
    );

    let before = sim.snapshot_json().unwrap();
    assert_eq!(
        engine::transfer_city(&sim.rules, &mut sim.game, city, founder),
        Err("recipient must be alive".into())
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);

    let district = center(&sim.game, city);
    let buildings = &mut sim.game.districts.get_mut(district).unwrap().buildings;
    buildings.install("tsikhe".into());
    buildings.install("renaissance_walls".into());
    let before = sim.snapshot_json().unwrap();
    let command = Command::System(SystemCommand::ResolveCapturedCity {
        city,
        disposition: CaptureDisposition::Liberate,
    });
    let error = Error::Invalid("captured building inventory rekey collision".into());
    assert_eq!(sim.validate(actor, &command), Err(error.clone()));
    assert_eq!(sim.execute(actor, command.clone()).unwrap_err(), error);
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert!(sim.game.systems.pending_captures.contains_key(&city));

    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .remove("renaissance_walls");
    let favor = sim.game.players.get(actor).unwrap().diplomatic_favor;
    sim.validate(actor, &command).unwrap();
    sim.execute(actor, command).unwrap();

    let revived = sim.game.players.get(founder).unwrap();
    assert!(revived.alive);
    assert_eq!(revived.cities, [city]);
    assert_eq!(revived.capital, Some(city));
    assert_eq!(
        sim.game.players.get(actor).unwrap().cities,
        [home, first_city]
    );
    let returned = sim.game.cities.get(city).unwrap();
    assert_eq!(returned.owner, founder);
    assert_eq!(returned.loyalty, 100);
    assert!(!returned.occupied);
    let tile = sim.game.board.get(returned.plot).unwrap();
    assert_eq!(tile.owner, Some(founder));
    assert_eq!(tile.city, Some(city));
    assert_eq!(tile.district, Some(district));
    assert!(
        sim.game
            .districts
            .get(district)
            .unwrap()
            .buildings
            .is_installed("renaissance_walls")
    );
    assert!(!sim.game.systems.pending_captures.contains_key(&city));
    let relation = sim.game.diplomacy.relation(actor, founder).unwrap();
    assert!(!relation.at_war);
    assert_eq!(relation.peace_until, sim.game.turn + 10);
    assert_eq!(
        sim.game.players.get(actor).unwrap().diplomatic_favor,
        favor + 100
    );
}

#[test]
fn keeping_a_captured_city_resumes_the_activations_standing_orders() {
    let (mut sim, home, city, _, _) = fixture();
    let actor = PlayerId(0);
    capture(&mut sim, actor, city);
    let start = sim.game.cities.get(home).unwrap().plot;
    let destination = sim.game.board.neighbors(start)[0];
    let marcher = unit(&mut sim, actor.0, "warrior", start);
    sim.game.units.get_mut(marcher).unwrap().standing_order = StandingOrder::MoveTo { destination };

    keep(&mut sim, actor, city);

    let arrived = sim.game.units.get(marcher).unwrap();
    assert_eq!(arrived.plot, destination);
    assert_eq!(arrived.standing_order, StandingOrder::None);
}

#[test]
fn military_capture_respects_the_new_owners_statue_of_liberty() {
    let (mut sim, host, city, _, _) = fixture();
    let key = "statue_of_liberty";
    let site = PlotId(18);
    sim.game.world.wonders.insert(key.into(), host);
    sim.game.world.wonder_sites.insert(
        site,
        WonderSite {
            city: host,
            kind: key.into(),
            layout: WonderLayout::default(),
            status: ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
    sim.game
        .cities
        .get_mut(host)
        .unwrap()
        .territory
        .insert(site);
    let tile = sim.game.board.get_mut(site).unwrap();
    tile.owner = Some(PlayerId(0));
    tile.terrain = Terrain::Coast;
    tile.wonder = Some(key.into());
    sim.game.cities.get_mut(city).unwrap().loyalty = 81;
    diplomacy::add_grievances(
        &mut sim.game,
        PlayerId(1),
        PlayerId(0),
        430,
        "war grievance",
    );
    assert!(!diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).always_full);

    capture(&mut sim, PlayerId(0), city);

    assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 100);
    let protected = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert!(protected.always_full);
    assert_eq!(protected.founder_grievances, 0);
}

#[test]
fn common_transfer_and_founder_recapture_preserve_existing_loyalty() {
    let (mut sim, _, city, _, _) = fixture();
    let founder = PlayerId(1);
    let loyalty = 73 * City::LOYALTY_SCALE + 123;
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .set_loyalty_units(loyalty);

    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(0)).unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty_units(), loyalty);

    capture(&mut sim, founder, city);
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty_units(), loyalty);
}

#[test]
fn founder_grievances_use_only_the_positive_directional_net_and_cap() {
    let (mut sim, _, city, _, _) = fixture();
    let (owner, founder) = (PlayerId(0), PlayerId(1));
    capture(&mut sim, owner, city);

    for (net, expected_units) in [
        (-49, 0),
        (0, 0),
        (1, -6),
        (150, -900),
        (426, -2556),
        (427, -2560),
        (900, -2560),
    ] {
        sim.game.systems.diplomacy.grievances = [(founder, owner, net + 50), (owner, founder, 50)]
            .into_iter()
            .map(|(victim, offender, remaining)| diplomacy::Grievance {
                victim,
                offender,
                turn: sim.game.turn,
                remaining,
                reason: "test balance".into(),
            })
            .collect();
        let breakdown = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
        assert_eq!(
            breakdown.founder_grievances_units(),
            expected_units,
            "net {net}"
        );
    }
}

#[test]
fn founder_grievances_follow_the_current_owner_even_without_a_capture() {
    let (mut sim, home, city, _, _) = fixture();
    let (owner, founder) = (PlayerId(0), PlayerId(1));
    let intermediary = add_major(&mut sim);
    let home_plot = sim.game.cities.get(home).unwrap().plot;
    support::city(&mut sim.game, intermediary.0, PlotId(188));
    diplomacy::add_grievances(&mut sim.game, founder, intermediary, 430, "war grievance");
    diplomacy::add_grievances(&mut sim.game, founder, owner, 43, "war grievance");
    diplomacy::add_grievances(&mut sim.game, intermediary, owner, 430, "war grievance");
    engine::transfer_city(&sim.rules, &mut sim.game, city, intermediary).unwrap();
    assert!(sim.game.systems.diplomacy.conquests.is_empty());
    assert!(!sim.game.cities.get(city).unwrap().occupied);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        -2560
    );

    sim.game.diplomacy.relation_mut(owner, intermediary).at_war = true;
    let attacker = capture(&mut sim, owner, city);
    keep(&mut sim, owner, city);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        -258
    );

    sim.game.units.get_mut(attacker).unwrap().plot = home_plot;
    capture(&mut sim, intermediary, city);
    keep(&mut sim, intermediary, city);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        -2560
    );
    // The earlier captor's own balance applies after the peaceful transfer.
    engine::transfer_city(&sim.rules, &mut sim.game, city, owner).unwrap();
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        -258
    );
}

#[test]
fn founder_grievances_survive_cession_and_affect_owner_observation_and_upkeep() {
    let (mut sim, _, city, _, _) = fixture();
    let (owner, founder) = (PlayerId(0), PlayerId(1));
    let garrison = capture(&mut sim, owner, city);
    keep(&mut sim, owner, city);
    diplomacy::add_grievances(&mut sim.game, founder, owner, 43, "war grievance");
    let joined_balance = diplomacy::grievances(&sim.game, founder, owner);
    let occupied = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(occupied.occupation, 0);
    assert!(occupied.founder_grievances < 0);
    let location = sim.game.cities.get(city).unwrap().plot;
    sim.game.units.get_mut(garrison).unwrap().plot = sim.game.board.neighbors(location)[0];
    let ungarrisoned = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(ungarrisoned.occupation, -5);
    assert_eq!(ungarrisoned.founder_grievances, occupied.founder_grievances);

    sim.game.turn = 10;
    diplomacy::on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        diplomacy::grievances(&sim.game, founder, owner),
        joined_balance
    );

    let peace = diplomacy::Terms {
        peace: true,
        ..Default::default()
    };
    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        owner,
        diplomacy::Command::Propose {
            target: founder,
            give: peace.clone(),
            receive: peace,
            duration: 10,
        },
    )
    .unwrap();
    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        founder,
        diplomacy::Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    assert!(!sim.game.cities.get(city).unwrap().occupied);
    let ceded_balance = diplomacy::grievances(&sim.game, founder, owner);
    assert!(ceded_balance > joined_balance);
    let ceded = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(ceded.occupation, 0);
    assert!(ceded.founder_grievances < 0);
    let restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(
        diplomacy::loyalty_breakdown(&restored.rules, &restored.game, city),
        ceded
    );

    let outsider = add_major(&mut sim);
    diplomacy::add_grievances(&mut sim.game, outsider, founder, 87, "unrelated grievance");
    let observed = diplomacy::observe(&sim.rules, &sim.game, owner);
    assert_eq!(observed.governors_citystates.loyalty[&city], ceded);
    assert!(
        !observed
            .grievances
            .iter()
            .any(|g| g.victim == outsider || g.offender == outsider)
    );
    let outsider_view = diplomacy::observe(&sim.rules, &sim.game, outsider);
    assert!(
        !outsider_view
            .governors_citystates
            .loyalty
            .contains_key(&city)
    );
    assert!(
        !outsider_view
            .grievances
            .iter()
            .any(|g| g.victim == owner || g.offender == owner)
    );

    // Compare settlement with a control that has no founder/owner grievance.
    sim.game.turn += 1;
    sim.game.cities.get_mut(city).unwrap().set_loyalty(50);
    let mut control = sim.game.clone();
    control
        .systems
        .diplomacy
        .grievances
        .retain(|g| g.victim != founder || g.offender != owner);
    diplomacy::on_round(&sim.rules, &mut control);
    diplomacy::on_round(&sim.rules, &mut sim.game);
    diplomacy::settle_city_loyalty(&sim.rules, &mut control, city);
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    let decayed_balance = diplomacy::grievances(&sim.game, founder, owner);
    assert!(decayed_balance < ceded_balance);
    let settled_penalty =
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units();
    assert!(settled_penalty < 0);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty_units(),
        control.cities.get(city).unwrap().loyalty_units() + settled_penalty
    );
}

#[test]
fn defeated_founder_stops_penalizing_loyalty_before_grievances_decay() {
    let (mut sim, _, city, _, _) = fixture();
    let (owner, founder) = (PlayerId(0), PlayerId(1));
    let last_city = sim
        .game
        .players
        .get(founder)
        .unwrap()
        .cities
        .iter()
        .copied()
        .find(|&id| id != city)
        .unwrap();
    capture(&mut sim, owner, city);
    keep(&mut sim, owner, city);
    capture(&mut sim, owner, last_city);
    keep(&mut sim, owner, last_city);
    assert!(!sim.game.players.get(founder).unwrap().alive);
    assert!(sim.game.diplomacy.relation(founder, owner).unwrap().at_war);

    sim.game.systems.diplomacy.grievances.clear();
    diplomacy::add_grievances(
        &mut sim.game,
        founder,
        owner,
        30,
        "remaining wartime grievance",
    );
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        0
    );
    diplomacy::on_round(&sim.rules, &mut sim.game);
    assert_eq!(diplomacy::grievances(&sim.game, founder, owner), 21);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).founder_grievances_units(),
        0
    );
    assert!(sim.game.diplomacy.relation(founder, owner).unwrap().at_war);
}
