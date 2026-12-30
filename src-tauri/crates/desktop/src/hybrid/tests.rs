use super::*;
use crate::screen::Area;
use std::time::Duration;

#[test]
fn her_regular_launchers_keep_the_same_pages_after_a_layout_change() {
    for args in [
        &[][..],
        &["--classic"],
        &["--hybrid"],
        &["--wakuwaku-at-login", "task"],
        &["--wakuwaku-at-login", "run"],
        &["--wakuwaku-out-of-job"],
        &["--hybrid", "--wakuwaku-out-of-job"],
        &["--native-preview=1"],
        &["--native-preview", "--classic"],
        &["--classic", "--native-preview"],
    ] {
        assert!(!native_preview_requested(args), "{args:?}");
    }
    assert!(native_preview_requested(["--native-preview"]));
    assert!(native_preview_requested([
        "--native-preview",
        "--wakuwaku-out-of-job"
    ]));
}

#[test]
fn supply_changes_cost_without_requesting_a_different_card() {
    let mut supply = Supply::default();
    assert_eq!(supply.budget(true, false).fps, 60);
    supply.plugged = Some(true);
    assert_eq!(
        supply.budget(true, false).network,
        Some(Duration::from_secs(2))
    );
    supply.plugged = Some(false);
    assert_eq!(supply.budget(true, false).fps, 30);
    assert_eq!(
        supply.budget(true, false).network,
        Some(Duration::from_secs(6))
    );
    supply.saver = true;
    assert!(!supply.budget(true, false).allow_panel);
    assert_eq!(supply.budget(true, false).network, None);
    supply.saver = false;
    supply.critical = true;
    assert_eq!(supply.budget(true, false).fps, 0);
    supply.critical = false;
    for (visible, quiet) in [(false, false), (false, true), (true, true)] {
        let b = supply.budget(visible, quiet);
        assert!(!b.allow_panel && b.network.is_none() && b.fps == 0);
    }
}

#[test]
fn placement_on_a_scaled_display_left_and_above_the_primary() {
    let a = Area {
        x: -2560,
        y: -200,
        w: 2560,
        h: 1368,
        sf: 1.5,
        mon: (-2560, -200, 2560, 1440),
    };
    let bar = Layout::for_area(a, true, true, false);
    assert_eq!(
        bar.resident,
        Rect {
            x: -2560,
            y: 1168,
            w: 2560,
            h: 72
        }
    );
    assert_eq!(bar.panel.y + bar.panel.h + 12, bar.resident.y);
    assert_eq!(bar.panel.w, 630);
    let cap = Layout::for_area(a, false, false, false);
    assert_eq!(
        cap.resident,
        Rect {
            x: -1451,
            y: -188,
            w: 342,
            h: 54
        }
    );
    assert_eq!(cap.panel.y, -122);
    let low = Layout::for_area(a, false, true, false);
    assert_eq!(low.resident.y + low.resident.h + 12, 1168);
    let emergency = Layout::for_area(a, true, true, true);
    assert_eq!(emergency.resident.y + emergency.resident.h, 1240);
}

#[test]
fn a_matching_device_needs_two_stages_and_a_new_frame() {
    let adapter = Some((-7, u32::MAX));
    let mut request = Handoff::new(adapter, 10);
    assert_eq!(request.confirm(9, 42, adapter, 8), Decision::Ignore);
    assert_eq!(
        request.confirm(10, 42, Some((0, u32::MAX)), 2),
        Decision::Reject
    );
    assert_eq!(request.confirm(10, 42, adapter, 1), Decision::Reject);
    assert_eq!(request.confirm(10, 42, adapter, 2), Decision::Reveal);
    request.expect(11);
    assert_eq!(request.confirm(10, 42, adapter, 3), Decision::Ignore);
    assert_eq!(request.confirm(11, 24, adapter, 3), Decision::Reject);
    assert_eq!(request.confirm(11, 42, adapter, 2), Decision::Ignore);
    assert_eq!(request.confirm(11, 42, adapter, 4), Decision::Adopt);
    assert_eq!(request.stage, Stage::Live);
}

#[test]
fn unknown_route_requires_a_real_device_and_prevents_silent_changes() {
    let mut request = Handoff::new(None, 3);
    assert_eq!(request.confirm(3, 1, None, 2), Decision::Reject);
    assert_eq!(request.confirm(3, 1, Some((0, 9)), 2), Decision::Reveal);
    request.expect(4);
    assert_eq!(request.confirm(4, 1, Some((0, 8)), 3), Decision::Reject);
    assert_eq!(request.confirm(4, 1, Some((0, 9)), 3), Decision::Adopt);
}

#[test]
fn pipe_checks_role_size_truncation_and_multiple_messages() {
    let mut buffer = vec![];
    pipe::hello(&mut buffer, Role::Panel).unwrap();
    assert!(pipe::accept(&buffer[..], Role::Resident).is_err());
    let mut source = &buffer[..];
    pipe::accept(&mut source, Role::Panel).unwrap();
    assert!(source.is_empty());
    assert!(pipe::read_event(&u32::MAX.to_le_bytes()[..]).is_err());
    assert!(pipe::read_command(&0u32.to_le_bytes()[..]).is_err());
    buffer.clear();
    let cmd = Command::Update(Box::new(State {
        clock: "22:56".into(),
        mood: "新消息".into(),
        quick: true,
        ..State::default()
    }));
    pipe::send_command(&mut buffer, &cmd).unwrap();
    assert!(pipe::read_command(&buffer[..buffer.len() - 1]).is_err());
    pipe::send_command(&mut buffer, &Command::Quit).unwrap();
    let mut input = &buffer[..];
    assert_eq!(pipe::read_command(&mut input).unwrap(), cmd);
    assert_eq!(pipe::read_command(&mut input).unwrap(), Command::Quit);
    let e = Event::Pong(u64::MAX);
    let mut buff = vec![];
    pipe::send_event(&mut buff, &e).unwrap();
    assert_eq!(pipe::read_event(&buff[..]).unwrap(), e);
}
