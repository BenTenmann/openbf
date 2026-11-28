//! Galactic Conquest over the network, end to end in virtual time: the host
//! (Republic) and a guest (CIS) take a turn of a campaign, fight its battle
//! as a lockstep round on the real map, and end with the same campaign.
use super::net_soak::{builder, scripted_profile};
use game::gc::{GcAction, GcBattleKind, GcBonus, GcFaction, GcSeat, GcState};
use game::netplay::virtual_net::VirtualNet;
use game::netplay::RoundSetup;
use net::{LinkParams, Micros};
use std::path::PathBuf;
use std::rc::Rc;

fn seat(slot: u8, side: GcFaction) -> GcSeat {
    GcSeat {
        slot,
        name: format!("Peer{slot}"),
        side,
    }
}

/// Side 1's first ground attack in reach: a planet it does not hold (the
/// other side's or neutral) with no fleet over it.
fn ground_attack(st: &GcState) -> Option<GcAction> {
    let side = GcFaction::Side0;
    st.fleets_of(side).iter().find_map(|f| {
        st.valid_moves_for(f.id)
            .into_iter()
            .find(|p| {
                game::gc::scenarios::planet_by_id(p).is_some()
                    && st.planet_owner(p) != Some(side)
                    && st.fleet_at(p, side.opponent()).is_none()
            })
            .map(|to| GcAction::MoveFleet {
                fleet_id: f.id,
                to_planet: to,
            })
    })
}

/// The campaign's turn and battle between two peers: the host attacks, both
/// sides play a card, the round is built from the campaign on every peer
/// (each on its own side's team, the cards in its modifiers), runs in
/// lockstep to a result (a one-minute time limit), both peers read the
/// same result, and the campaign the host resolves reaches the guest the
/// same, as the lobby carries it.
#[test]
fn a_gc_battle_runs_in_lockstep_and_both_peers_end_with_the_same_campaign() {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let assets = crate_dir.join("../../assets_baked");
    let missions = crate_dir.join("../../missions");

    let (mut st, order) = (0..game::gc::scenarios::SCENARIOS.len())
        .find_map(|i| {
            let st = GcState::new(
                i,
                vec![seat(0, GcFaction::Side0), seat(1, GcFaction::Side1)],
                7,
            );
            let order = ground_attack(&st)?;
            Some((st, order))
        })
        .expect("a ground attack in reach in some scenario");
    st.owned_bonuses = [vec![GcBonus::Leader], vec![GcBonus::Garrison]];
    st.apply_for(0, st.revision, order).unwrap();
    let battle = st.pending_battle.clone().expect("a battle");
    assert_eq!(battle.kind, GcBattleKind::Ground);
    if !assets.join(&battle.map).join("manifest.ron").exists() {
        eprintln!("SKIP: {} is not baked", battle.map);
        return;
    }
    let seen = st.revision;
    for (slot, side, card) in [
        (0, GcFaction::Side0, GcBonus::Leader),
        (1, GcFaction::Side1, GcBonus::Garrison),
    ] {
        st.apply_for(
            slot,
            seen,
            GcAction::PlayCard {
                side,
                card: Some(card),
            },
        )
        .unwrap();
    }
    assert!(st.battle_ready());
    let battle = st.pending_battle.clone().unwrap();

    let session = ui::shell::SessionOptions {
        con_timer: 1,
        ..Default::default()
    };
    let setup = RoundSetup::galactic_conquest(
        &st,
        &battle,
        &missions,
        &session,
        &game::profile::Profile::default(),
        vec![
            (0, "Peer0".into(), scripted_profile(0)),
            (1, "Peer1".into(), scripted_profile(1)),
        ],
    );
    let teams: Vec<_> = setup.humans.iter().map(|h| h.team).collect();
    assert!(
        teams[0].is_some() && teams[0] != teams[1],
        "opposite teams: {teams:?}"
    );
    let mods = setup.gc.as_ref().expect("the campaign's modifiers");
    let army = |side: GcFaction| side.army_code(st.era);
    assert!(
        mods.for_faction(army(GcFaction::Side0)).unwrap().force_hero,
        "the Leader card"
    );
    assert!(
        mods.for_faction(army(GcFaction::Side1))
            .unwrap()
            .ticket_bonus_pct
            > 0,
        "the Garrison card"
    );

    let (scene, load) =
        game::assets::load_battle_scene(&assets.join(&battle.map), &battle.mode).unwrap();
    assert!(
        load.layer.is_some(),
        "{} needs its Conquest layer",
        battle.map
    );
    let link = LinkParams {
        latency: Micros::from_millis(30),
        jitter: Micros::from_millis(5),
        loss: 0.02,
        duplicate: 0.0,
        reorder: 0.0,
    };
    let mut v = VirtualNet::new(
        11,
        link,
        "test-build",
        scripted_profile(0).encode(),
        builder(Rc::new(scene), assets.clone(), missions.clone()),
    );
    v.join("Peer1", 101, scripted_profile(1).encode(), 18.0);
    assert!(v.run_until(20_000, |v| v.nodes[1].peer.local_slot == 1));
    v.host_load(&setup);
    assert!(
        v.run_until(150_000, |v| v
            .nodes
            .iter()
            .all(|n| n.walk.as_ref().is_some_and(|w| w.sim.outcome.is_some()))),
        "the round was decided on both peers"
    );
    assert_eq!(v.checker.mismatch_count, 0, "{:?}", v.checker.mismatches);
    for n in &v.nodes {
        assert!(n.build_error.is_none(), "{}: {:?}", n.name, n.build_error);
    }
    let ends: Vec<_> = v
        .nodes
        .iter()
        .map(|n| super::windowed::gc_round_end(n.walk.as_ref().unwrap()))
        .collect();
    assert_eq!(ends[0], ends[1], "both peers read the same result");

    // The host resolves the battle; the guest gets the campaign as the
    // lobby state carries it.
    let mut host = st;
    let before = host.planet_owner(&battle.planet);
    let winner = host
        .battle_winner(ends[0].clone().expect("decided").as_deref())
        .expect("a winner");
    host.resolve_battle(winner);
    assert!(host.pending_battle.is_none());
    // The attacker takes the planet; a defender holds it as it was (a
    // neutral planet stays neutral).
    let expected = if winner == battle.attacker {
        Some(winner)
    } else {
        before
    };
    assert_eq!(
        host.planet_owner(&battle.planet),
        expected,
        "{} after {winner:?} won",
        battle.planet
    );
    // `LobbyState::gc` is the campaign in the lobby state's JSON.
    let guest: GcState = serde_json::from_slice(&serde_json::to_vec(&host).unwrap())
        .expect("the campaign as the lobby carries it");
    assert_eq!(
        serde_json::to_value(&guest).unwrap(),
        serde_json::to_value(&host).unwrap(),
        "the guest's campaign is the host's"
    );
    assert_eq!(guest.revision, host.revision);
}
