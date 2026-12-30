use super::*;

fn near_end() -> Playback {
    let mut player = Playback::new(2., true);
    let event = player.request("play", |_| {
        Ok(json!({"status":"playing", "position":6.4, "duration":8}))
    });
    assert!(matches!(
        event,
        Event::Media {
            position: 6,
            duration: 8,
            ..
        }
    ));
    assert!(player.due.is_some());
    player
}

fn reply(player: &mut Playback, status: &str) -> Event {
    player.request("tick", |cmd| {
        assert_eq!(cmd["op"], "tick");
        Ok(json!({"status":status}))
    })
}

#[test]
fn dropped_tick_at_six_of_eight_seconds_recovers_and_advances_once() {
    let mut player = near_end();
    let before = Instant::now();
    let wait = reply(&mut player, "unavailable");
    assert!(player.due.is_some_and(|due| due > before));
    // No guessed progress, chapter count, or quiz error while waiting.
    assert!(matches!(
        wait,
        Event::Media {
            position: 0,
            duration: 0,
            advanced: false,
            ..
        }
    ));
    let event = player.request("tick", |cmd| {
        assert_eq!(cmd["op"], "tick");
        assert_eq!(cmd["recover"], true);
        assert_eq!(cmd["rate"], 2.);
        assert_eq!(cmd["next"], true);
        assert_eq!(cmd["suppressAdvance"], false);
        Ok(json!({"status":"next"}))
    });
    assert!(matches!(event, Event::Media { advanced: true, .. }));
    assert!(player.due.is_some());
    player.request("tick", |cmd| {
        assert_ne!(cmd["recover"], true);
        assert_eq!(cmd["suppressAdvance"], true);
        Ok(json!({"status":"playing"}))
    });
    assert!(player.due.is_some());
    assert!(matches!(
        reply(&mut player, "ended"),
        Event::Media {
            status: "播放已结束",
            advanced: false,
            ..
        }
    ));
    assert!(player.due.is_none());
}

#[test]
fn transient_budget_is_bounded_and_rearmed_by_playing() {
    let mut player = near_end();
    for _ in 0..3 {
        reply(&mut player, "unavailable");
        assert!(player.due.is_some());
        reply(&mut player, "playing");
    }
    for _ in 0..2 {
        reply(&mut player, "unavailable");
        assert!(player.due.is_some());
    }
    assert!(matches!(reply(&mut player, "unavailable"), Event::Error(_)));
    assert!(player.due.is_none());
}

#[test]
fn failed_or_unsafe_observations_stop_even_during_chapter_load() {
    for switching in [false, true] {
        for status in [
            "blocked",
            "changed",
            "ambiguous",
            "paused",
            "invalid",
            "closed",
        ] {
            let mut player = near_end();
            if switching {
                reply(&mut player, "next");
            }
            if status == "closed" {
                player.request("tick", |_| Err("窗口已关闭"));
            } else {
                reply(&mut player, status);
            }
            assert!(player.due.is_none(), "{status} during switch={switching}");
        }
    }
}

#[test]
fn transient_does_not_replay_a_command_or_override_pause() {
    for op in ["play", "pause"] {
        let mut player = near_end();
        reply(&mut player, "unavailable");
        assert!(player.due.is_some());
        player.request(op, |cmd| {
            assert_eq!(cmd["op"], op);
            Ok(json!({"status":"unavailable"}))
        });
        assert!(player.due.is_none());
    }
}

#[test]
fn a_recovered_chapter_click_cannot_count_twice() {
    let mut player = near_end();
    reply(&mut player, "unavailable");
    assert!(matches!(
        reply(&mut player, "next"),
        Event::Media { advanced: true, .. }
    ));
    reply(&mut player, "unavailable");
    let duplicate = player.request("tick", |cmd| {
        assert_eq!(cmd["suppressAdvance"], true);
        assert_eq!(cmd["recover"], true);
        Ok(json!({"status":"next"}))
    });
    assert!(matches!(duplicate, Event::Error(_)));
    assert!(player.due.is_none());
}
