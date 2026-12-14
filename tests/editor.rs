use live_formant::{editor::*, engine::LFDisplay};
use std::time::{Duration, Instant};

#[test]
fn gestures() {
    let mut e = Editor::default();
    for (i, [x, y, w, h]) in BOXES[..9].iter().copied().enumerate() {
        assert_eq!(hit(x + w / 2., y + h / 2.), i as i32);
        assert!(w >= 44. && h >= 44.);
    }
    assert_eq!(hit(728., 330.), -1);
    assert!(e.action(1, 1, 456., 120., false).is_empty());
    assert!(matches!(
        &e.action(2, 1, 524., 120., false)[..],
        [Action::Begin(0), Action::Value(0, 1.)]
    ));
    e.action(2, 1, 592., 120., true);
    assert_eq!(e.values[0], 1.1);
    e.update(Some([2., 0., 0., 0., 0.]), None, Instant::now());
    e.action(2, 1, 558., 120., false);
    assert_eq!(e.values[0], 1.5);
    assert!(matches!(
        &e.action(5, 1, 0., 0., false)[..],
        [Action::Value(0, 0.), Action::End(0)]
    ));
    assert!(e.action(4, 1, 0., 0., false).is_empty());
    e.action(1, 7, 313., 355., false);
    e.action(2, 7, 313., 373., false);
    assert_eq!(e.values[3], -3.);
    e.action(4, 7, 0., 0., false);
    assert_eq!(e.action(3, 8, 0., 0., false).len(), 3);
    assert_eq!(e.values, [0.; 5]);
    assert_eq!(e.action(6, 3, 0., 0., true).len(), 2);
    assert_eq!(e.action(6, 3, 0., 0., true).len(), 1);
    assert_eq!(e.action(4, 3, 0., 0., true).len(), 1);
    assert_eq!(e.values[1], 0.02);
}
#[test]
fn status_and_focus() {
    let t = Instant::now();
    let mut e = Editor::default();
    for ja in [false, true] {
        e.ja = ja;
        e.stream(3);
        let status = |e: &Editor, ms| e.info(t + Duration::from_millis(ms)).status;
        assert_eq!(status(&e, 0), e.tr("No display data", "表示データなし"));
        e.action(0, 0, 0., 0., false);
        for (v, col) in [(0., 0x004f50), (1., 0xffffff)] {
            e.values[4] = v;
            let mut scene = Scene::default();
            scene.draw(&e, &e.info(t));
            assert_eq!(scene.0.last().unwrap().color, col);
        }
        let mut d = LFDisplay {
            frames: 64,
            rate: 48000,
            flags: 32,
            ..Default::default()
        };
        e.update(None, Some(d), t);
        assert_eq!(
            status(&e, 499),
            e.tr("Bypassed · Original level", "バイパス中 · 原音の音量")
        );
        assert_eq!(status(&e, 500), e.tr("No display data", "表示データなし"));
        e.stream(1);
        assert_eq!(status(&e, 501), e.tr("Standby", "待機中"));
        e.stream(2);
        assert_eq!(
            status(&e, 501),
            e.tr("Unsupported sample rate", "未対応のサンプルレート")
        );
        d.flags = 8 | 64;
        e.update(None, Some(d), t);
        assert_eq!(
            status(&e, 1999),
            e.tr("Input error · Check source", "入力異常 · 音源を確認")
        );
        assert_eq!(status(&e, 2000), e.tr("No display data", "表示データなし"));
        d.flags = 16 | 32;
        e.update(None, Some(d), t);
        e.stream(1);
        assert_eq!(
            status(&e, 3000),
            e.tr(
                "Muted · Restart processing in host",
                "消音中 · ホストで処理を再開"
            )
        );
    }
}

#[test]
fn live_readings_and_warnings() {
    let now = Instant::now();
    for ja in [false, true] {
        let mut editor = Editor::default();
        editor.ja = ja;
        let mut frame = LFDisplay {
            rate: 48000,
            frames: 64,
            applied: [1., -0.5],
            peak: 1.,
            ..Default::default()
        };
        let mut scene = Scene::default();
        for (flags, parameter, en, jp) in [
            (0, None, "Neutral", "変更なし"),
            (0, Some(2), "Tone only", "音色・音量のみ"),
            (0, Some(0), "Tracking", "追従中"),
            (2, Some(0), "Reduced shift", "移動量を制限中"),
            (4, Some(1), "Reduced shift", "移動量を制限中"),
            (128, Some(1), "Analyzing", "分析中"),
            (1, Some(0), "No input", "入力なし"),
        ] {
            let mut values = [0.; 5];
            if let Some(index) = parameter {
                values[index] = 2.;
            }
            frame.flags = flags;
            frame.peak = if flags == 1 { 0. } else { 0.5 };
            editor.update(Some(values), Some(frame), now);
            let info = editor.info(now);
            assert_eq!(info.status, editor.tr(en, jp));
            scene.draw(&editor, &info);
            let markers: Vec<_> = scene
                .0
                .iter()
                .filter(|d| d.kind == 4)
                .map(|d| d.x)
                .collect();
            let label = editor.labels(1, &info).1;
            if flags & (1 | 128) == 0 {
                assert_eq!(markers, [524., 422.]);
                assert!(label.ends_with(editor.tr("Applied +1.00", "適用 +1.00")));
            } else {
                assert!(markers.is_empty());
                assert!(!label.contains(editor.tr("Applied", "適用")));
            }
        }

        frame.flags = 64;
        frame.peak = 1.;
        editor.update(None, Some(frame), now);
        let info = editor.info(now);
        scene.draw(&editor, &info);
        let bars: Vec<_> = scene
            .0
            .iter()
            .filter(|d| d.kind == 0 && d.y == 351.)
            .map(|d| d.color)
            .collect();
        assert_eq!(bars.len(), 36);
        assert_eq!(bars[..30], [0x75dfcf; 30]);
        assert_eq!(bars[30..35], [0xffba76; 5]);
        assert_eq!(bars[35], 0xff9d88);
        let overload = editor.tr("Overload", "音量超過");
        assert!(editor.labels(9, &info).1.ends_with(overload));
        for (ms, active) in [(1999, true), (2000, false)] {
            let t = now + Duration::from_millis(ms);
            frame.flags = 0;
            frame.peak = 0.25;
            editor.update(None, Some(frame), t);
            let info = editor.info(t);
            assert_eq!(editor.labels(9, &info).1.ends_with(overload), active);
            scene.draw(&editor, &info);
            assert_eq!(
                scene
                    .0
                    .iter()
                    .any(|d| d.text == string_bytes(editor.tr("!   Overload", "!   音量超過"))),
                active
            );
        }
        frame.flags = 16;
        frame.peak = 0.;
        let t = now + Duration::from_secs(3);
        editor.update(None, Some(frame), t);
        let info = editor.info(t);
        assert_eq!(editor.labels(9, &info).1, editor.tr("Muted", "消音"));
        scene.draw(&editor, &info);
        assert!(scene.0.iter().any(|d| d.text == string_bytes("!")));
    }
}

#[test]
fn switching_controls_balances_gestures() {
    let mut editor = Editor::default();
    editor.action(6, 1, 0., 0., false);
    assert!(matches!(
        editor.action(7, 3, 0., 0., false).as_slice(),
        [Action::End(0), Action::Begin(1), Action::Value(1, -0.1)]
    ));
    assert!(matches!(
        editor.action(0, 5, 0., 0., false).as_slice(),
        [Action::End(1)]
    ));
    assert!(editor.action(2, 1, 680., 120., false).is_empty());
    assert!(editor.action(5, 1, 0., 0., false).is_empty());
    assert_eq!(editor.values, [0.1, -0.1, 0., 0., 0.]);
}
