use super::*;

#[test]
fn primary_recheck_rejects_changed_or_unidentified_candidates() {
    for (fresh, current, expected) in [
        (Some(vec![42]), vec![42], PickedGame::One(42)),
        (Some(vec![41]), vec![41], PickedGame::None),
        (Some(vec![42, 43]), vec![42, 43], PickedGame::None),
        (Some(vec![42]), vec![41], PickedGame::None),
        (None, vec![42], PickedGame::None),
    ] {
        let (send, result) = std::sync::mpsc::channel();
        let check = PrimaryCheck {
            pid: 42,
            candidates: vec![42],
            result,
        };
        assert_eq!(check.poll(Some(&current)), PickedGame::Pending);
        send.send(fresh).unwrap();
        assert_eq!(check.poll(Some(&current)), expected);
    }
}

#[test]
fn forwarding_rechecks_windows_after_primary_confirmation() {
    for window in [Some(42), None, Some(43)] {
        let mut query = GameQuery::default();
        let (send, result) = std::sync::mpsc::channel();
        let (resend, reresult) = std::sync::mpsc::channel();
        let candidates = || Some(vec![42, 43]);
        let no_primary = || panic!("primary is already being checked");
        assert_eq!(
            query.poll(candidates(), || Some(result), |_, _| Some(Some(42))),
            PickedGame::Pending
        );
        assert_eq!(
            query.poll(candidates(), no_primary, |_, _| panic!(
                "primary is pending"
            )),
            PickedGame::Pending
        );
        send.send(candidates()).unwrap();
        assert_eq!(
            query.poll(candidates(), no_primary, |_, pids| {
                assert_eq!(pids, [42, 43]);
                None
            }),
            PickedGame::Pending
        );
        if window == Some(42) {
            assert_eq!(
                query.poll(candidates(), || Some(reresult), |_, _| Some(window)),
                PickedGame::Pending
            );
            assert_eq!(
                query.poll(candidates(), no_primary, |_, _| panic!(
                    "primary is pending"
                )),
                PickedGame::Pending
            );
            resend.send(candidates()).unwrap();
            assert_eq!(
                query.poll(candidates(), no_primary, |_, _| panic!(
                    "primary is confirmed"
                )),
                PickedGame::One(42)
            );
        } else {
            assert_eq!(
                query.poll(candidates(), no_primary, |_, _| Some(window)),
                PickedGame::None
            );
        }
    }
}

#[test]
fn a_primary_change_after_the_window_check_stops_forwarding() {
    for fresh_changed in [true, false] {
        let mut query = GameQuery::default();
        let (send, result) = std::sync::mpsc::channel();
        let (resend, reresult) = std::sync::mpsc::channel();
        let candidates = || Some(vec![42, 43]);
        let no_primary = || panic!("primary is already being checked");
        assert_eq!(
            query.poll(candidates(), || Some(result), |_, _| Some(Some(42))),
            PickedGame::Pending
        );
        send.send(candidates()).unwrap();
        assert_eq!(
            query.poll(candidates(), no_primary, |_, pids| {
                assert_eq!(pids, [42, 43]);
                None
            }),
            PickedGame::Pending
        );
        assert_eq!(
            query.poll(candidates(), || Some(reresult), |_, _| Some(Some(42))),
            PickedGame::Pending
        );
        if fresh_changed {
            resend.send(Some(vec![43])).unwrap();
            assert_eq!(
                query.poll(candidates(), no_primary, |_, _| panic!(
                    "primary is pending"
                )),
                PickedGame::None
            );
        } else {
            resend.send(candidates()).unwrap();
            assert_eq!(
                query.poll(Some(vec![42, 43, 44]), no_primary, |_, _| panic!(
                    "primary is pending"
                )),
                PickedGame::None
            );
        }
    }
}

#[test]
fn unidentified_openxr_clients_are_not_used_for_forwarding() {
    fn windows(_: &[u32]) -> Option<Option<u32>> {
        panic!("no identified candidates to query");
    }
    assert_eq!(pick_game(None, windows), PickedGame::None);
    assert_eq!(pick_game(Some(&[]), windows), PickedGame::None);
    assert_eq!(pick_game(Some(&[10]), |_| None), PickedGame::Pending);
    assert_eq!(
        pick_game(Some(&[10]), |_| Some(Some(10))),
        PickedGame::One(10)
    );
}

#[test]
fn the_game_is_the_only_candidate_with_a_window() {
    let windows = |pid: u32| Some(pid == 30);
    assert_eq!(pick_window(&[10, 20, 30], windows), Some(Some(30)));
    assert_eq!(pick_window(&[10, 20], windows), Some(None));
    assert_eq!(pick_window(&[30, 40], |_| Some(true)), Some(None));
    let pending = |pid: u32| if pid == 10 { None } else { Some(true) };
    assert_eq!(pick_window(&[10, 20], pending), None);
    assert_eq!(pick_window(&[20, 10], pending), None);
}
